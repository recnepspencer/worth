//! Committing one phase of a branch commit to its derived graph: the rows
//! as of that phase, every key the phase changed, and the targets the
//! commit created, deleted or overwrote. The seal settles afterwards.
//! Replay applies the resulting records directly.

use std::collections::{BTreeMap, BTreeSet};

use worth_id::{EntityId, SchemaAspectId, Stamp};
use worth_signal::{Batch, NodeId, RowChange as Change};
use worth_value::Value;

use super::fault::signal;
use super::state::{ChildSpec, DerivedState, Target};
use crate::rows::{
    aspect_key, phase_stamp, source_record, DirectoryRow, RowChange, RowKey, RowSpace, Scope,
    SystemCluster, AUTHORED,
};
use crate::schema::Schema;
use crate::Error;

/// How one commit changes the set of targets.
struct TargetChanges {
    /// New targets, for entities the commit created and for outputs
    /// someone other than their producer wrote. A woken keyed child keeps
    /// the key and payload its parent published.
    declare: BTreeMap<Target, ChildSpec>,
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
    (before, rows): (&RowSpace, &RowSpace),
    changes: &[&RowChange],
    stamp: Stamp,
    observes: &dyn Fn(EntityId, SchemaAspectId) -> Result<bool, Error>,
    canonical: bool,
) -> Result<(Vec<NodeId>, Vec<NodeId>), Error> {
    let inherited = state.inherited_moves(changes)?;
    let moved = super::crossings::crossings(schema, (before, rows), changes, &inherited)?;
    let deferred = state.deferred_crossed(&moved);
    let mut targets = target_changes(state, schema, changes, inherited)?;
    // Other images wait for settlement, which still plans with the prior.
    let deleted = changes
        .iter()
        .filter(|change| change.after.is_none() && is_directory(&change.key));
    state.footprints.retire(deleted.map(|c| c.key))?;
    targets
        .declare
        .extend(state.wake(schema, changes, &deferred));
    let mut batch = Batch::new();
    batch.rows(state.source, rows.tree().clone(), keyed(changes));
    for node in &targets.remove {
        batch.remove(*node);
    }
    // The rows and both images of each one moved commit as one step, so no
    // reader of a crossed region can stay clean beside a marked sibling.
    batch.crossings(state.source, moved.clone());
    let invalidation = state.graph.commit(stamp, batch).map_err(signal)?;
    let mut reached = BTreeSet::new();
    for (node, _) in invalidation.crossed() {
        if let Some(target) = state.target_of(node) {
            reached.insert(target);
        }
    }
    if canonical {
        state.record_skips(schema, &moved, &reached);
    }
    for node in targets.remove {
        state.forget(node);
    }
    let mut declared = Vec::new();
    state.graph.track_registration_wakes();
    for (target, child) in targets.declare {
        let Some(node) = state.declare_for_phase(schema, rows, (target, child), observes)? else {
            continue;
        };
        declared.push(node);
    }
    // Registering a new produced key marks previously empty ranges
    // after graph.commit. Include those readers in replay and rebase.
    declared.extend(state.graph.take_registration_wakes());
    declared.extend_from_slice(invalidation.entered());
    let refreshed = state.graph.take_refreshed_ranges();
    for node in &refreshed {
        if let Some(target) = state.target_of(*node) {
            state.touch(target);
        }
    }
    for node in &declared {
        if let Some(target) = state.target_of(*node) {
            state.touch(target);
        }
    }
    Ok((declared, refreshed))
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

/// Advance the marked subset, phase by phase, without evaluation.
pub(super) fn advance_marking(
    mut state: DerivedState,
    schema: &Schema,
    head: &RowSpace,
    changes: &[RowChange],
    clock: u64,
    observes: &dyn Fn(EntityId, SchemaAspectId) -> Result<bool, Error>,
) -> Result<(DerivedState, BTreeSet<Target>), Error> {
    let mut marked = BTreeSet::new();
    let mut phases = BTreeMap::new();
    for change in changes {
        phases
            .entry(change.phase)
            .or_insert_with(Vec::new)
            .push(change.clone());
    }
    let mut before = head.clone();
    for (phase, edits) in phases {
        let mut rows = before.clone();
        rows.apply_phased(&edits, clock)?;
        let named: Vec<_> = edits.iter().collect();
        let (nodes, refreshed) = commit_phase(
            &mut state,
            schema,
            (&before, &rows),
            &named,
            phase_stamp(clock, phase),
            observes,
            false,
        )?;
        before = rows;
        marked.extend(
            nodes
                .into_iter()
                .chain(refreshed)
                .filter_map(|node| state.target_of(node)),
        );
    }
    Ok((state, marked))
}

/// The targets `changes` create, delete, move or overwrite.
fn target_changes(
    state: &DerivedState,
    schema: &Schema,
    changes: &[&RowChange],
    inherited: Vec<Target>,
) -> Result<TargetChanges, Error> {
    let mut found = TargetChanges {
        remove: inherited.iter().filter_map(|&t| state.node_of(t)).collect(),
        declare: inherited.into_iter().map(|t| (t, None)).collect(),
    };
    let (mut created, mut deleted) = (Vec::new(), BTreeSet::new());
    for change in changes {
        let key = &change.key;
        if is_directory(key) {
            let entity = key.entity();
            match (&change.before, &change.after) {
                (None, Some(_)) => created.push(entity),
                (Some(_), None) => {
                    for (decl, _) in schema.derived_for_table(entity.table()) {
                        state.nodes_of_entity(decl, entity, &mut found.remove);
                    }
                    deleted.insert(entity);
                }
                // An entity moved to another cluster has its outputs
                // produced at its new placement, whether or not a row of
                // them was materialized at the old one. Its keyed children
                // are placed nowhere, so they keep their nodes and reads.
                (Some(before), Some(after))
                    if DirectoryRow::decode(before.cell())?.cluster
                        != DirectoryRow::decode(after)?.cluster =>
                {
                    for (decl, _) in schema.derived_for_table(entity.table()) {
                        found
                            .remove
                            .extend(state.node_of(Target::root(decl, entity)));
                    }
                    created.push(entity);
                }
                _ => {}
            }
        } else {
            // Release all old keys before registering replacements.
            for (target, _) in replacements(schema, change) {
                if let Some(node) = state.node_of(target) {
                    found.remove.push(node);
                    found.declare.insert(target, None);
                }
            }
        }
    }
    let mut roots = Vec::new();
    for entity in created {
        declare_for(schema, entity, &mut roots);
    }
    found.declare.extend(roots.into_iter().map(|t| (t, None)));
    // A deleted entity's output rows go with it; no node replaces its own.
    found
        .declare
        .retain(|target, _| !deleted.contains(&target.1));
    found.remove.sort_unstable();
    found.remove.dedup();
    Ok(found)
}

/// Every target of a created `entity`.
pub(super) fn declare_for(schema: &Schema, entity: EntityId, declare: &mut Vec<Target>) {
    declare.extend(
        schema
            .derived_for_table(entity.table())
            // Occupancy runs at the closed population boundary. Only the
            // occupied child rows have producer nodes.
            .filter(|(_, d)| d.occupancy.is_none())
            .map(|(decl, _)| Target::root(decl, entity)),
    );
}

pub(super) fn is_directory(key: &RowKey) -> bool {
    key.scope() == Scope::Branch && key.cluster() == SystemCluster::Directory.id()
}

/// Overwritten outputs and moved rank postings need fresh nodes. Live
/// settlement and cold admission must bind exactly the same replacements.
/// Source births and deaths are covered by the child's directory change.
pub(super) fn replacements<'a>(
    schema: &'a Schema,
    change: &RowChange,
) -> impl Iterator<Item = (Target, &'a crate::schema::DerivedDecl)> {
    let key = change.key;
    let id = key.entity();
    let authored = key.bundled() && change.phase == AUTHORED;
    let moved = key == source_record(id) && change.before.is_some() && change.after.is_some();
    let active = authored || moved;
    active
        .then(|| schema.derived_for_table(id.table()))
        .into_iter()
        .flatten()
        .filter_map(move |(n, decl)| {
            let posting = decl
                .rank_input()
                .is_some_and(|field| moved || field == key.aspect());
            let replaced = authored && decl.output == key.aspect();
            (replaced || posting).then_some((Target::root(n, id), decl))
        })
}

/// The output key of `target` as placed in `rows`.
pub(super) fn output(schema: &Schema, rows: &RowSpace, target: Target) -> Result<RowKey, Error> {
    let decl = schema.numbered(target.0)?;
    if schema.derived_table(decl)? != target.1.table() {
        return Err(Error::Schema("derived target table"));
    }
    if target.is_child() {
        return Ok(RowKey::new(
            Scope::Volatile,
            SystemCluster::Emissions.id(),
            target.1,
            decl.output(),
        )
        .with_item(target.2));
    }
    let place = rows
        .get(&crate::rows::directory_key(target.1))?
        .ok_or(Error::Corrupt("missing derived subject"))?;
    output_key(
        schema,
        rows,
        decl,
        DirectoryRow::decode(place.cell())?,
        target.1,
    )
}

/// Each rank has one root key. Inheriting subjects tie-break by identity.
/// Its place is known before any user output is evaluated.
pub(super) fn output_key(
    schema: &Schema,
    rows: &RowSpace,
    declared: &crate::schema::DerivedDecl,
    place: DirectoryRow,
    entity: EntityId,
) -> Result<RowKey, Error> {
    let Some(field) = declared.rank_input() else {
        return Ok(aspect_key(place, entity, declared.output()));
    };
    if schema.inherits_rank(entity.table()) {
        let (rank, root) = crate::indexes::position(schema, rows, entity)?;
        root.ok_or(Error::Corrupt("missing inherited rank"))?;
        return Ok(RowKey::rank_key(place.cluster, entity.table(), field, rank).with_item(entity));
    }
    let atom = rows.get(&aspect_key(place, entity, field))?;
    let Some([Value::UInt(rank)]) = atom.as_ref().and_then(|a| a.cell().inline()) else {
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
        (target, child): (Target, ChildSpec),
        observes: &dyn Fn(EntityId, SchemaAspectId) -> Result<bool, Error>,
    ) -> Result<Option<NodeId>, Error> {
        match self.declare(schema, rows, target, child) {
            Err(Error::Signal(worth_signal::Error::DuplicateObligation { node }))
                if let Some(key) = self.output_of(node)
                    && key.scope() == Scope::Volatile =>
            {
                if let Some(Target(_, holder, _)) = self.target_of(node)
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
