//! Scoped invariants, decided by the spine over the rows a transaction
//! leaves. Each rule maps every row the transaction changed, or whose
//! followed neighbourhood it moved (`followed`) — where it stood on the
//! head the transaction began on and where it stands now — to the scope
//! it reaches, and checks each distinct scope once. Every scope is read
//! through the tracked draft (its placements, its owner edges, its
//! partition or table range, every hop of its followed paths and the rows
//! they reach), so the writer fence re-proves
//! each row a rule relied on: a commit rebased onto a moved head kept
//! every rule exactly when no row it read moved, and is otherwise refused
//! to run again on the new head.

use std::collections::BTreeSet;

use worth_id::{EntityId, ScopeKey, TableId};
use worth_value::Value;

use super::followed::{self, Touched};
use super::{changes, FloorCheck, RuleAccess, RuleIndexes};
use crate::indexes::IndexSet;
use crate::rows::{
    aspect_key, cluster_of, directory_key, directory_range, locate, targets, DirectoryRow, Draft,
    Edge, RowKey, Scope, StoredCell, PRESENCE,
};
use crate::schema::{ChangedRow, InvariantDecl, InvariantScope, OwnerEdge, Schema, ScopedRow};
use crate::schema::{InvariantInput, ScopeCheck, ScopePrepare};
use crate::Error;
use worth_exec::{
    issue_root_work, unbounded_budget, uncancellable_token, ExecutionRequestPolicy, Work,
};

/// Decides every scoped invariant over the scopes `touched` reaches: the
/// rule's own rows it changed, and the rows whose followed edges or
/// neighbours it changed. A rule nothing reaches is not evaluated.
pub(super) fn check_scoped(
    schema: &Schema,
    draft: &mut Draft,
    touched: &Touched<'_>,
    floors: FloorCheck<'_>,
    access: RuleAccess<'_>,
    work: &Work,
) -> Result<(), Error> {
    let mut rules = Rules {
        schema,
        floors,
        access,
        work,
        current: None,
    };
    for invariant in schema.invariants() {
        let (select, check) = match &invariant.input {
            InvariantInput::Rows { prepare, check } => (prepare, check),
            InvariantInput::Changes { inputs, check } => {
                let edges = touched
                    .added
                    .iter()
                    .map(|e| (*e, true))
                    .chain(touched.removed.iter().map(|e| (*e, false)));
                changes::decide(
                    (invariant.name, inputs, check),
                    draft,
                    touched.rows.iter().copied(),
                    edges,
                    false,
                )?;
                continue;
            }
            InvariantInput::Nonnegative(aspect) => {
                rules
                    .floors
                    .decide(schema, invariant, *aspect, draft, false)?;
                continue;
            }
        };
        let mut subjects: BTreeSet<EntityId> = (touched.rows.iter())
            .filter(|e| e.table() == invariant.table)
            .copied()
            .collect();
        followed::reach(invariant.paths(), draft, touched, &mut subjects)?;
        rules.decide(invariant, (select, check), draft, subjects)?;
    }
    Ok(())
}

/// Decides every scoped invariant over every row of its table, as a
/// branch reconciling to a program's rules must.
pub(super) fn check_every_scope(
    schema: &Schema,
    draft: &mut Draft,
    floors: FloorCheck<'_>,
    entities: &[EntityId],
    edges: &[Edge],
) -> Result<(), Error> {
    let work = issue_root_work(
        ExecutionRequestPolicy::Serial,
        unbounded_budget(),
        uncancellable_token(),
    );
    let access = RuleAccess {
        audience: None,
        disclose: &mut |_, _, _| Ok(true),
    };
    let mut rules = Rules {
        schema,
        floors,
        access,
        work: &work,
        current: None,
    };
    for invariant in schema.invariants() {
        let (select, check) = match &invariant.input {
            InvariantInput::Rows { prepare, check } => (prepare, check),
            InvariantInput::Changes { inputs, check } => {
                changes::decide(
                    (invariant.name, inputs, check),
                    draft,
                    entities.iter().copied(),
                    edges.iter().map(|e| (*e, true)),
                    true,
                )?;
                continue;
            }
            InvariantInput::Nonnegative(aspect) => {
                rules
                    .floors
                    .decide(schema, invariant, *aspect, draft, true)?;
                continue;
            }
        };
        let rows = table_rows(draft, invariant.table)?;
        let rows = rows.into_iter().map(|(entity, _)| entity);
        rules.decide(invariant, (select, check), draft, rows)?;
    }
    Ok(())
}

fn prepare(
    invariant: &InvariantDecl,
    select: &ScopePrepare,
    changed: ChangedRow,
) -> Result<InvariantScope, Error> {
    select(changed).map_err(|refusal| Error::RuleViolated {
        rule: invariant.name,
        message: refusal.0,
    })
}

struct Rules<'a, 'f, 'd> {
    schema: &'a Schema,
    work: &'a Work,
    floors: FloorCheck<'f>,
    access: RuleAccess<'d>,
    current: Option<IndexSet>,
}

impl Rules<'_, '_, '_> {
    /// Checks each distinct scope `subjects` reach once.
    fn decide(
        &mut self,
        invariant: &InvariantDecl,
        (select, check): (&ScopePrepare, &ScopeCheck),
        draft: &mut Draft,
        subjects: impl IntoIterator<Item = EntityId>,
    ) -> Result<(), Error> {
        let mut scopes = BTreeSet::new();
        let mut affected = BTreeSet::new();
        for entity in subjects {
            for changed in changed_rows(invariant, draft, entity)? {
                let scope = prepare(invariant, select, changed)?;
                if scope == InvariantScope::Changed {
                    affected.insert(entity);
                }
                scopes.insert(scope);
            }
        }
        for scope in scopes {
            let decision = if scope == InvariantScope::Changed {
                self.changed(invariant, check, draft, &affected)?
            } else {
                let reading = ScopeReading {
                    table: invariant.table,
                    reads: &invariant.reads,
                    owner: invariant.owner,
                    changed: None,
                    identity_clustered: self.schema.in_disclosure_class(invariant.table),
                };
                let mut rows = load_scope(&reading, draft, scope)?;
                followed::neighbors(invariant.paths(), draft, &mut rows, None)?;
                check(scope, &rows, None)
            };
            decision.map_err(|refusal| Error::RuleViolated {
                rule: invariant.name,
                message: refusal.0,
            })?;
        }
        Ok(())
    }

    fn changed(
        &mut self,
        invariant: &InvariantDecl,
        check: &ScopeCheck,
        draft: &mut Draft,
        affected: &BTreeSet<EntityId>,
    ) -> Result<Result<(), crate::schema::InvariantRefusal>, Error> {
        let mut rows = Vec::new();
        for &id in affected {
            if !self.access.visible(draft, id, &[])? {
                continue;
            }
            if !self.access.visible(draft, id, &invariant.reads)? {
                return Err(Error::Schema(
                    "a changed-row rule requires a fully disclosed record",
                ));
            }
            if let Some(row) = followed::transition(draft, id, &invariant.reads)? {
                rows.push(row);
            }
        }
        if rows.is_empty() {
            return Ok(Ok(()));
        }
        followed::neighbors(invariant.paths(), draft, &mut rows, Some(&mut self.access))?;
        let (candidate, fence) = match &mut self.floors {
            FloorCheck::Draft { base, probes, .. } => {
                if self.current.is_none() {
                    self.current = Some(base.prefix(self.schema, draft)?);
                }
                (
                    self.current
                        .as_ref()
                        .ok_or(Error::Schema("missing rule indexes"))?,
                    Some((*base, &mut **probes)),
                )
            }
            FloorCheck::Selected(base) | FloorCheck::Review(base, ..) => (*base, None),
        };
        let prior = draft.base().clone();
        let mut indexes = RuleIndexes {
            schema: self.schema,
            candidate,
            fence,
            work: self.work,
        };
        indexes.decide(
            (invariant.table, &invariant.reads),
            draft,
            (&prior, &rows),
            &mut self.access,
            |reads| check(InvariantScope::Changed, &rows, Some(reads)),
        )
    }
}

/// Where `entity` stood on the base head and where it stands now: each
/// placement it has, with the parent it hangs from there. Its present
/// placement and parent are read through the draft; its base placement
/// is what its own writes are judged against, and records no dependency.
fn changed_rows(
    invariant: &InvariantDecl,
    draft: &mut Draft,
    entity: EntityId,
) -> Result<impl Iterator<Item = ChangedRow> + use<>, Error> {
    let before = match draft.base().get(&directory_key(entity))? {
        Some(row) => Some(DirectoryRow::decode(row.cell())?),
        None => None,
    };
    let after = locate(draft, entity)?;
    let parent_key = |at| (invariant.owner).map(|owner| aspect_key(at, entity, owner.parent));
    let mut prior = None;
    if let Some(at) = before {
        let cell = match parent_key(at) {
            Some(key) => draft.base().get(&key)?.map(|row| row.cell().clone()),
            None => None,
        };
        prior = Some(changed(entity, at.scope, cell));
    }
    let mut current = None;
    if let Some(at) = after {
        let cell = match parent_key(at) {
            Some(key) => draft.get(&key)?,
            None => None,
        };
        current = Some(changed(entity, at.scope, cell));
    }
    Ok(prior
        .into_iter()
        .chain(current.filter(|row| Some(*row) != prior)))
}

fn changed(entity: EntityId, scope: ScopeKey, parent: Option<StoredCell>) -> ChangedRow {
    let parent = match parent.as_ref().and_then(StoredCell::inline) {
        Some([Value::Entity(parent)]) => Some(*parent),
        _ => None,
    };
    ChangedRow {
        entity,
        scope,
        parent,
    }
}

/// What a scope check reads: the rows of one table, the aspects it reads of
/// each, the owner edge a children scope follows and, for a gate, the
/// entities its movement changed, which a changed-rows scope reads.
pub(super) struct ScopeReading<'r> {
    pub(crate) table: TableId,
    pub(crate) reads: &'r [worth_id::SchemaAspectId],
    pub(crate) owner: Option<OwnerEdge>,
    pub(crate) changed: Option<&'r BTreeSet<EntityId>>,
    pub(crate) identity_clustered: bool,
}

/// The rows of `scope` standing on the draft, in id order, each with the
/// aspects `invariant` reads; every read is tracked.
pub(super) fn load_scope(
    invariant: &ScopeReading<'_>,
    draft: &mut Draft,
    scope: InvariantScope,
) -> Result<Vec<ScopedRow>, Error> {
    let entities: Vec<EntityId> = match scope {
        InvariantScope::Row(entity) => vec![entity],
        InvariantScope::ChildrenOf(parent) => {
            let owner = invariant.owner.ok_or(Error::Schema(
                "a children scope names an invariant over an owned table",
            ))?;
            targets(draft, parent, owner.relation)?
        }
        InvariantScope::Partition(partition) if !invariant.identity_clustered => {
            partition_rows(draft, invariant.table, partition)?
        }
        InvariantScope::Partition(partition) => (table_rows(draft, invariant.table)?.into_iter())
            .filter(|(_, scope)| *scope == partition)
            .map(|(entity, _)| entity)
            .collect(),
        InvariantScope::Table => (table_rows(draft, invariant.table)?.into_iter())
            .map(|(entity, _)| entity)
            .collect(),
        InvariantScope::Changed => {
            let changed = invariant.changed.ok_or(Error::Schema(
                "a changed-rows scope reads the rows a gated movement changed",
            ))?;
            changed.iter().copied().collect()
        }
    };
    let mut rows = Vec::with_capacity(entities.len());
    for entity in entities {
        if entity.table() != invariant.table {
            continue;
        }
        rows.extend(followed::read_row(draft, entity, invariant.reads)?);
    }
    Ok(rows)
}

/// Every entity of `table` in `partition`'s cluster, in id order.
fn partition_rows(
    draft: &mut Draft,
    table: TableId,
    partition: ScopeKey,
) -> Result<Vec<EntityId>, Error> {
    let range = RowKey::tables_range(Scope::Branch, cluster_of(partition), [table, table]);
    let mut candidates = Vec::new();
    draft.scan(&range, |key, _| {
        if key.aspect() == PRESENCE {
            candidates.push(key.entity());
        }
    })?;
    let mut found = Vec::with_capacity(candidates.len());
    for entity in candidates {
        if locate(draft, entity)?.is_some_and(|at| at.scope == partition) {
            found.push(entity);
        }
    }
    Ok(found)
}

/// Every entity of `table` with its scope, in id order. The scan is
/// tracked as a range, so a concurrent create, delete or move in the
/// table refuses the commit that relied on it.
pub(super) fn table_rows(
    draft: &mut Draft,
    table: TableId,
) -> Result<Vec<(EntityId, ScopeKey)>, Error> {
    let mut found = Vec::new();
    let mut corrupt = false;
    draft.scan(
        &directory_range(table),
        |key, cell| match DirectoryRow::decode(cell) {
            Ok(placement) => found.push((key.entity(), placement.scope)),
            Err(_) => corrupt = true,
        },
    )?;
    match corrupt {
        true => Err(Error::Corrupt("entity directory row")),
        false => Ok(found),
    }
}
