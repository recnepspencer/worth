//! Noncanonical-cluster placement markers (`SystemCluster::Noncanonical`) and
//! canonical partition scans for partition-scoped invariants.

use std::ops::RangeInclusive;

use worth_id::{EntityId, ScopeKey, TableId};

use crate::rows::{
    cell, cluster_of, locate, DirectoryRow, Draft, RowKey, Scope, SystemCluster, PRESENCE,
};
use crate::schema::Schema;
use crate::Error;

/// Marker key for a non-class entity placed outside `cluster_of(scope)`.
pub(super) fn noncanonical_key(entity: EntityId) -> RowKey {
    RowKey::system(SystemCluster::Noncanonical, entity, PRESENCE)
}

/// Range of noncanonical-cluster markers for `table`.
pub(super) fn noncanonical_range(table: TableId) -> RangeInclusive<RowKey> {
    noncanonical_key(EntityId::new(table, 0, 0))
        ..=noncanonical_key(EntityId::new(table, u64::MAX, u32::MAX))
}

/// Every entity of `table` in `partition`'s canonical cluster, in id order.
pub(super) fn partition_rows(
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

fn tracks_noncanonical(schema: &Schema, table: TableId) -> bool {
    !schema.in_disclosure_class(table) && schema.invariants().iter().any(|inv| inv.table == table)
}

/// Maintains the noncanonical-cluster marker for one non-class entity placement change
/// on tables that declare scoped invariants.
pub(crate) fn sync_noncanonical(
    schema: &Schema,
    draft: &mut Draft,
    entity: EntityId,
    old: Option<DirectoryRow>,
    new: Option<DirectoryRow>,
) -> Result<(), Error> {
    if !tracks_noncanonical(schema, entity.table()) {
        return Ok(());
    }
    let was = old.is_some_and(|at| at.cluster != cluster_of(at.scope));
    let now = new.is_some_and(|at| at.cluster != cluster_of(at.scope));
    match (was, now) {
        (false, true) => draft.put(noncanonical_key(entity), cell(Vec::new())),
        (true, false) => draft.delete(noncanonical_key(entity)),
        _ => Ok(()),
    }
}

/// Rebuilds all noncanonical-cluster markers from the branch directory on reconcile.
pub(super) fn rebuild_noncanonical(schema: &Schema, draft: &mut Draft) -> Result<(), Error> {
    let existing = RowKey::cluster_range(Scope::Branch, SystemCluster::Noncanonical.id());
    let mut stale = Vec::new();
    draft.scan(&existing, |key, _| stale.push(*key))?;
    for key in stale {
        draft.delete(key)?;
    }
    let directory = RowKey::cluster_range(Scope::Branch, SystemCluster::Directory.id());
    let mut placed = Vec::new();
    draft.scan(&directory, |key, fields| {
        if tracks_noncanonical(schema, key.entity().table()) {
            placed.push((key.entity(), fields.clone()));
        }
    })?;
    for (entity, fields) in placed {
        let at = DirectoryRow::decode(&fields)?;
        if at.cluster != cluster_of(at.scope) {
            draft.put(noncanonical_key(entity), cell(Vec::new()))?;
        }
    }
    Ok(())
}
