//! Committing one phase of a branch commit to its derived graph: the rows
//! as of that phase, every key the phase changed, and the targets the
//! commit created, deleted or overwrote. Nothing evaluates here; the seal
//! settles afterwards, and replay leaves the marked nodes for the next
//! settlement.

use std::collections::BTreeSet;

use worth_id::{EntityId, SchemaAspectId, Stamp};
use worth_signal::{Batch, NodeId, RowChange as Change};
use worth_value::Value;

use super::fault::signal;
use super::state::{decl_numbers, DerivedState, Target};
use crate::rows::{
    aspect_key, phase_stamp, DirectoryRow, RowChange, RowKey, RowSpace, Scope, SystemCluster,
    AUTHORED, RESERVED_CLUSTERS,
};
use crate::schema::Schema;
use crate::Error;

/// How one commit changes the set of targets.
#[derive(Default)]
struct TargetChanges {
    /// New targets, for entities the commit created and for outputs
    /// someone other than their producer wrote.
    declare: Vec<Target>,
    /// Nodes leaving the graph: their entity was deleted, or their output
    /// was overwritten and a new node replaces them.
    remove: Vec<NodeId>,
}

/// Commits `changes`, the keys of phase `stamp` of a commit, with `rows`
/// the rows as of that phase. Answers the nodes that may need settling:
/// those the commit marked and those it declared. Targets are declared
/// once the nodes they replace are gone, so a new node takes over the
/// output row its predecessor produced.
pub(crate) fn commit_phase(
    state: &mut DerivedState,
    schema: &Schema,
    rows: &RowSpace,
    changes: &[&RowChange],
    stamp: Stamp,
    observes: &dyn Fn(EntityId, SchemaAspectId) -> Result<bool, Error>,
) -> Result<Vec<NodeId>, Error> {
    let mut targets = target_changes(state, schema, changes)?;
    targets.declare.extend(state.wake(schema, changes));
    targets.declare.sort_unstable();
    targets.declare.dedup();
    let mut batch = Batch::new();
    batch.rows(state.source, rows.tree().clone(), keyed(changes));
    for node in &targets.remove {
        batch.remove(*node);
    }
    let invalidation = state.graph.commit(stamp, batch).map_err(signal)?;
    for node in targets.remove {
        state.forget(node);
    }
    let mut declared = Vec::with_capacity(targets.declare.len());
    let mut posted = false;
    for target in &targets.declare {
        let Some(node) = state.declare_for_phase(schema, rows, *target, observes)? else {
            continue;
        };
        posted |= state
            .output_of(node)
            .is_some_and(|key| key.scope() == Scope::Volatile);
        declared.push(node);
    }
    // Registering a new produced key marks previously empty ranges
    // after graph.commit. Include those readers in replay and rebase.
    if posted {
        declared = state.unsettled();
    } else {
        declared.extend_from_slice(invalidation.entered());
    }
    if state.base.is_some() {
        for node in &declared {
            if let Some(target) = state.target_of(*node) {
                state.touch(target);
            }
        }
    }
    Ok(declared)
}

/// What `changes` did, each to its own logical row: the graph keys an
/// entity's aspects apart though its bundle holds them in one entry.
fn keyed(changes: &[&RowChange]) -> Vec<Change<RowKey>> {
    changes
        .iter()
        .map(|change| match change.after {
            Some(_) => Change::Written { key: change.key },
            None => Change::Removed { key: change.key },
        })
        .collect()
}

/// `state` advanced over a commit at branch clock `clock` from `head`,
/// phase by phase, as the writer committed it; nothing is settled.
pub(crate) fn advance(
    state: DerivedState,
    schema: &Schema,
    head: &RowSpace,
    changes: &[RowChange],
    clock: u64,
) -> Result<DerivedState, Error> {
    Ok(advance_marking(state, schema, head, changes, clock)?.0)
}

/// [`advance`], also answering every target the commit left to settle.
pub(super) fn advance_marking(
    mut state: DerivedState,
    schema: &Schema,
    head: &RowSpace,
    changes: &[RowChange],
    clock: u64,
) -> Result<(DerivedState, BTreeSet<Target>), Error> {
    let mut marked = BTreeSet::new();
    let mut phases: Vec<_> = changes.iter().map(|change| change.phase).collect();
    phases.sort_unstable();
    phases.dedup();
    for phase in phases {
        let through: Vec<RowChange> = changes
            .iter()
            .filter(|change| change.phase <= phase)
            .cloned()
            .collect();
        let mut rows = head.clone();
        rows.apply_phased(&through, clock)?;
        let named: Vec<&RowChange> = changes
            .iter()
            .filter(|change| change.phase == phase)
            .collect();
        let nodes = commit_phase(
            &mut state,
            schema,
            &rows,
            &named,
            phase_stamp(clock, phase),
            &|_, _| Ok(true),
        )?;
        marked.extend(nodes.into_iter().filter_map(|node| state.target_of(node)));
    }
    Ok((state, marked))
}

/// The targets `changes` create, delete, move or overwrite.
fn target_changes(
    state: &DerivedState,
    schema: &Schema,
    changes: &[&RowChange],
) -> Result<TargetChanges, Error> {
    let decls = schema.derived();
    let mut found = TargetChanges::default();
    let (mut created, mut deleted) = (Vec::new(), BTreeSet::new());
    for change in changes {
        let key = &change.key;
        if is_directory(key) {
            let entity = key.entity();
            match (&change.before, &change.after) {
                (None, Some(_)) => created.push(entity),
                (Some(_), None) => {
                    found.remove.extend(
                        decl_numbers(decls).filter_map(|(decl, _)| state.node_of((decl, entity))),
                    );
                    deleted.insert(entity);
                }
                // An entity moved to another cluster has its outputs
                // produced at its new placement, whether or not a row of
                // them was materialized at the old one.
                (Some(before), Some(after))
                    if DirectoryRow::decode(before.cell())?.cluster
                        != DirectoryRow::decode(after)?.cluster =>
                {
                    found.remove.extend(
                        decl_numbers(decls).filter_map(|(decl, _)| state.node_of((decl, entity))),
                    );
                    created.push(entity);
                }
                _ => {}
            }
        } else if change.phase == AUTHORED
            && key.scope() == Scope::Branch
            && key.cluster() < RESERVED_CLUSTERS
        {
            // An output written by anyone but its producer is recomputed:
            // a fresh node replaces the one whose output no longer matches.
            for (decl, derived) in decl_numbers(decls) {
                let target = (decl, key.entity());
                // Changing rank replaces the posting at its old key. All
                // old keys are released before any new ones are registered.
                if (derived.output == key.aspect() || derived.rank_input() == Some(key.aspect()))
                    && let Some(node) = state.node_of(target)
                {
                    found.remove.push(node);
                    found.declare.push(target);
                }
            }
        }
    }
    for entity in created {
        declare_for(schema, entity, &mut found.declare)?;
    }
    // A deleted entity's output rows go with it; no node replaces its own.
    found
        .declare
        .retain(|(_, entity)| !deleted.contains(entity));
    found.declare.sort_unstable();
    found.declare.dedup();
    found.remove.sort_unstable();
    found.remove.dedup();
    Ok(found)
}

/// Every target of a created `entity`.
pub(super) fn declare_for(
    schema: &Schema,
    entity: EntityId,
    declare: &mut Vec<Target>,
) -> Result<(), Error> {
    for (decl, derived) in decl_numbers(schema.derived()) {
        if schema.derived_table(derived)? == entity.table() {
            declare.push((decl, entity));
        }
    }
    Ok(())
}

pub(super) fn is_directory(key: &RowKey) -> bool {
    key.scope() == Scope::Branch && key.cluster() == SystemCluster::Directory.id()
}

/// Each rank has one producer key, independent of the number of stages.
/// Its place is known before any user output is evaluated.
pub(super) fn output_key(
    rows: &RowSpace,
    declared: &crate::schema::DerivedDecl,
    place: DirectoryRow,
    entity: EntityId,
) -> Result<RowKey, Error> {
    let Some(field) = declared.rank_input() else {
        return Ok(aspect_key(place, entity, declared.output()));
    };
    let atom = rows.get(&aspect_key(place, entity, field))?;
    let Some([Value::UInt(rank)]) = atom.as_ref().map(|a| a.cell().as_ref()) else {
        return Err(Error::Producer("missing or invalid authored rank".into()));
    };
    Ok(RowKey::rank_key(
        place.cluster,
        entity.table(),
        field,
        *rank,
    ))
}

impl DerivedState {
    /// A disclosed preview can refuse a rank collision only when its
    /// reader sees both claims. Keep the existing posting in that private
    /// graph if either claim is withheld. Real commits always refuse.
    pub(crate) fn declare_for_phase(
        &mut self,
        schema: &Schema,
        rows: &RowSpace,
        target: Target,
        observes: &dyn Fn(EntityId, SchemaAspectId) -> Result<bool, Error>,
    ) -> Result<Option<NodeId>, Error> {
        match self.declare(schema, rows, target) {
            Err(Error::Signal(worth_signal::Error::DuplicateObligation { node }))
                if let Some(key) = self.output_of(node)
                    && key.scope() == Scope::Volatile =>
            {
                if let Some((_, holder)) = self.target_of(node)
                    && (!observes(target.1, key.aspect())? || !observes(holder, key.aspect())?)
                {
                    return Ok(None);
                }
                Err(Error::RuleViolated {
                    rule: "distinct_subject_ranks",
                    message: "two subjects of one owner have the same rank".into(),
                })
            }
            result => result.map(Some),
        }
    }
}
