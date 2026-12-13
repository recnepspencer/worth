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
use super::{changes, FloorCheck};
use crate::rows::{
    aspect_key, directory_key, directory_range, locate, targets, DirectoryRow, Draft, Edge,
};
use crate::schema::{ChangedRow, InvariantDecl, InvariantScope, OwnerEdge, Schema, ScopedRow};
use crate::schema::{InvariantInput, ScopeCheck, ScopePrepare};
use crate::Error;

/// Decides every scoped invariant over the scopes `touched` reaches: the
/// rule's own rows it changed, and the rows whose followed edges or
/// neighbours it changed. A rule nothing reaches is not evaluated.
pub(super) fn check_scoped(
    schema: &Schema,
    draft: &mut Draft,
    touched: &Touched<'_>,
    mut floors: FloorCheck<'_>,
) -> Result<(), Error> {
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
                floors.decide(schema, invariant, *aspect, draft, false)?;
                continue;
            }
        };
        let mut subjects: BTreeSet<EntityId> = (touched.rows.iter())
            .filter(|e| e.table() == invariant.table)
            .copied()
            .collect();
        followed::reach(invariant, draft, touched, &mut subjects)?;
        let mut scopes = BTreeSet::new();
        for entity in subjects {
            for changed in changed_rows(invariant, draft, entity)? {
                scopes.insert(prepare(invariant, select, changed)?);
            }
        }
        decide(invariant, check, draft, scopes)?;
    }
    Ok(())
}

/// Decides every scoped invariant over every row of its table, as a
/// branch reconciling to a program's rules must.
pub(super) fn check_every_scope(
    schema: &Schema,
    draft: &mut Draft,
    mut floors: FloorCheck<'_>,
    entities: &[EntityId],
    edges: &[Edge],
) -> Result<(), Error> {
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
                floors.decide(schema, invariant, *aspect, draft, true)?;
                continue;
            }
        };
        let mut scopes = BTreeSet::new();
        for (entity, _) in table_rows(draft, invariant.table)? {
            for changed in changed_rows(invariant, draft, entity)? {
                scopes.insert(prepare(invariant, select, changed)?);
            }
        }
        decide(invariant, check, draft, scopes)?;
    }
    Ok(())
}

fn prepare(
    invariant: &InvariantDecl,
    select: &ScopePrepare,
    changed: ChangedRow,
) -> Result<InvariantScope, Error> {
    let violated = |message: String| Error::RuleViolated {
        rule: invariant.name,
        message,
    };
    match select(changed).map_err(|refusal| violated(refusal.0))? {
        InvariantScope::Changed => Err(violated(
            "an invariant chooses the scope each changed key reaches; the changed-rows scope is a gate's".into(),
        )),
        scope @ (InvariantScope::Row(_)
        | InvariantScope::ChildrenOf(_)
        | InvariantScope::Partition(_)
        | InvariantScope::Table) => Ok(scope),
    }
}

fn decide(
    invariant: &InvariantDecl,
    check: &ScopeCheck,
    draft: &mut Draft,
    scopes: BTreeSet<InvariantScope>,
) -> Result<(), Error> {
    for scope in scopes {
        let reading = ScopeReading {
            table: invariant.table,
            reads: &invariant.reads,
            owner: invariant.owner,
            changed: None,
        };
        let mut rows = load_scope(&reading, draft, scope)?;
        followed::neighbors(invariant, draft, &mut rows)?;
        check(scope, &rows).map_err(|refusal| Error::RuleViolated {
            rule: invariant.name,
            message: refusal.0,
        })?;
    }
    Ok(())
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
    let prior = if let Some(placement) = before {
        let parent = match invariant.owner {
            Some(owner) => parent_of(
                draft
                    .base()
                    .get(&aspect_key(placement, entity, owner.parent))?
                    .as_ref()
                    .map(|row| row.cell().as_ref()),
            ),
            None => None,
        };
        Some(changed(entity, placement.scope, parent))
    } else {
        None
    };
    let current = if let Some(placement) = after {
        let parent = match invariant.owner {
            Some(owner) => parent_of(
                draft
                    .get(&aspect_key(placement, entity, owner.parent))?
                    .as_deref(),
            ),
            None => None,
        };
        Some(changed(entity, placement.scope, parent))
    } else {
        None
    };
    Ok(prior
        .into_iter()
        .chain(current.filter(|row| Some(*row) != prior)))
}

fn changed(entity: EntityId, scope: ScopeKey, parent: Option<EntityId>) -> ChangedRow {
    ChangedRow {
        entity,
        scope,
        parent,
    }
}

fn parent_of(cell: Option<&[Value]>) -> Option<EntityId> {
    match cell {
        Some([Value::Entity(parent)]) => Some(*parent),
        _ => None,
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
