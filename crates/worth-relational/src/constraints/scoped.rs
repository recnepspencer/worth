//! Scoped invariants, decided by the spine over the rows a transaction
//! leaves. Each rule maps every row the transaction changed — where it
//! stood on the head the transaction began on and where it stands now —
//! to the scope it reaches, and checks each distinct scope once. Every
//! scope is read through the tracked draft (its placements, its owner
//! edges, its partition or table range), so the writer fence re-proves
//! each row a rule relied on: a commit rebased onto a moved head kept
//! every rule exactly when no row it read moved, and is otherwise refused
//! to run again on the new head.

use std::collections::BTreeSet;

use worth_id::{EntityId, ScopeKey, TableId};
use worth_value::Value;

use crate::rows::{aspect_key, directory_key, locate, targets, DirectoryRow, Draft, RowKey};
use crate::schema::{ChangedRow, InvariantDecl, InvariantScope, OwnerEdge, Schema, ScopedRow};
use crate::Error;

/// Decides every scoped invariant over the scopes `entities` reach.
pub(crate) fn check_scoped(
    schema: &Schema,
    draft: &mut Draft,
    entities: &BTreeSet<EntityId>,
) -> Result<(), Error> {
    for invariant in schema.invariants() {
        let mut scopes = BTreeSet::new();
        for entity in entities.iter().filter(|e| e.table() == invariant.table) {
            for changed in changed_rows(invariant, draft, *entity)? {
                scopes.insert(prepare(invariant, changed)?);
            }
        }
        decide(invariant, draft, scopes)?;
    }
    Ok(())
}

/// Decides every scoped invariant over every row of its table, as a
/// branch reconciling to a program's rules must.
pub(crate) fn check_every_scope(schema: &Schema, draft: &mut Draft) -> Result<(), Error> {
    for invariant in schema.invariants() {
        let mut scopes = BTreeSet::new();
        for (entity, _) in table_rows(draft, invariant.table)? {
            for changed in changed_rows(invariant, draft, entity)? {
                scopes.insert(prepare(invariant, changed)?);
            }
        }
        decide(invariant, draft, scopes)?;
    }
    Ok(())
}

fn prepare(invariant: &InvariantDecl, changed: ChangedRow) -> Result<InvariantScope, Error> {
    (invariant.prepare)(changed).map_err(|refusal| Error::RuleViolated {
        rule: invariant.name,
        message: refusal.0,
    })
}

fn decide(
    invariant: &InvariantDecl,
    draft: &mut Draft,
    scopes: BTreeSet<InvariantScope>,
) -> Result<(), Error> {
    for scope in scopes {
        let reading = ScopeReading {
            table: invariant.table,
            reads: &invariant.reads,
            owner: invariant.owner,
        };
        let rows = load_scope(&reading, draft, scope)?;
        (invariant.check)(scope, &rows).map_err(|refusal| Error::RuleViolated {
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
) -> Result<Vec<ChangedRow>, Error> {
    let before = match draft.base().get(&directory_key(entity))? {
        Some(row) => Some(DirectoryRow::decode(row.cell())?),
        None => None,
    };
    let after = locate(draft, entity)?;
    let mut rows = Vec::with_capacity(2);
    if let Some(placement) = before {
        let parent = match invariant.owner {
            Some(owner) => parent_of(
                draft
                    .base()
                    .get(&aspect_key(placement, entity, owner.parent))?
                    .map(|row| row.cell().to_vec()),
            ),
            None => None,
        };
        rows.push(changed(entity, placement.scope, parent));
    }
    if let Some(placement) = after {
        let parent = match invariant.owner {
            Some(owner) => parent_of(
                draft
                    .get(&aspect_key(placement, entity, owner.parent))?
                    .map(|cell| cell.to_vec()),
            ),
            None => None,
        };
        let row = changed(entity, placement.scope, parent);
        if !rows.contains(&row) {
            rows.push(row);
        }
    }
    Ok(rows)
}

fn changed(entity: EntityId, scope: ScopeKey, parent: Option<EntityId>) -> ChangedRow {
    ChangedRow {
        entity,
        scope,
        parent,
    }
}

fn parent_of(cell: Option<Vec<Value>>) -> Option<EntityId> {
    match cell.as_deref() {
        Some([Value::Entity(parent)]) => Some(*parent),
        _ => None,
    }
}

/// What a scope check reads: the rows of one table, the aspects it reads of
/// each, and the owner edge a children scope follows.
pub(crate) struct ScopeReading<'r> {
    pub(crate) table: TableId,
    pub(crate) reads: &'r [worth_id::SchemaAspectId],
    pub(crate) owner: Option<OwnerEdge>,
}

/// The rows of `scope`, in id order, each with the aspects `invariant`
/// reads; every read is tracked.
pub(crate) fn load_scope(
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
    };
    let mut rows = Vec::with_capacity(entities.len());
    for entity in entities {
        if entity.table() != invariant.table {
            continue;
        }
        let Some(placement) = locate(draft, entity)? else {
            continue;
        };
        let mut aspects = Vec::with_capacity(invariant.reads.len());
        for aspect in invariant.reads {
            let key = aspect_key(placement, entity, *aspect);
            aspects.push(draft.get(&key)?.map(|cell| cell.to_vec()));
        }
        rows.push(ScopedRow {
            entity,
            scope: placement.scope,
            aspects,
        });
    }
    Ok(rows)
}

/// Every entity of `table` with its scope, in id order. The scan is
/// tracked as a range, so a concurrent create, delete or move in the
/// table refuses the commit that relied on it.
fn table_rows(draft: &mut Draft, table: TableId) -> Result<Vec<(EntityId, ScopeKey)>, Error> {
    let range: std::ops::RangeInclusive<RowKey> = directory_key(EntityId::new(table, 0, 0))
        ..=directory_key(EntityId::new(table, u64::MAX, u32::MAX));
    let mut found = Vec::new();
    let mut corrupt = false;
    draft.scan(&range, |key, cell| match DirectoryRow::decode(cell) {
        Ok(placement) => found.push((key.entity(), placement.scope)),
        Err(_) => corrupt = true,
    })?;
    match corrupt {
        true => Err(Error::Corrupt("entity directory row")),
        false => Ok(found),
    }
}
