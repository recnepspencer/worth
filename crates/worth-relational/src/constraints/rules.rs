//! Row rules: declared shapes, exclusive aspect groups and partition
//! isolation (with reverse-reference indexing so entity deletes and scope
//! moves check only `O(log N + incoming_refs)` instead of scanning the branch).

use std::collections::BTreeSet;
use std::ops::RangeInclusive;

use worth_id::{EntityId, SchemaAspectId, ScopeKey, TableId};
use worth_value::{GraphBreach, Value};

use super::Held;
use crate::rows::{
    aspect_key, cell, cluster_of, directory_range, locate, DirectoryRow, Draft, RowKey, RowSpace,
    Scope, StoredCell, SystemCluster, PRESENCE,
};
use crate::schema::{MergeLaw, PartitionRule, Schema};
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

/// Maintains the noncanonical-cluster marker for one non-class entity placement change.
pub(crate) fn sync_noncanonical(
    schema: &Schema,
    draft: &mut Draft,
    entity: EntityId,
    old: Option<DirectoryRow>,
    new: Option<DirectoryRow>,
) -> Result<(), Error> {
    if schema.in_disclosure_class(entity.table()) {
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
        if !schema.in_disclosure_class(key.entity().table()) {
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

/// Whether `rows` holds any non-class entity placed outside `cluster_of(scope)`
/// without its noncanonical marker (e.g., after a disclosure-class removal rollout).
pub fn has_unmarked_noncanonical(schema: &Schema, rows: &RowSpace) -> Result<bool, Error> {
    let directory = RowKey::cluster_range(Scope::Branch, SystemCluster::Directory.id());
    let mut found = Ok(false);
    rows.scan_while(&directory, |key, row| {
        if schema.in_disclosure_class(key.entity().table()) {
            return Ok(true);
        }
        let at = DirectoryRow::decode(row.cell())?;
        if at.cluster != cluster_of(at.scope)
            && rows.get(&noncanonical_key(key.entity()))?.is_none()
        {
            found = Ok(true);
            return Ok(false);
        }
        Ok(true)
    })?;
    found
}

/// Reverse-reference key `(target, aspect, source)` in `IsolatedRefs`.
fn isolated_ref_key(target: EntityId, aspect: SchemaAspectId, source: EntityId) -> RowKey {
    RowKey::system(SystemCluster::IsolatedRefs, target, aspect).with_item(source)
}

/// Updates reverse-reference entries for one isolated aspect row change.
pub(crate) fn sync_isolated_refs(
    schema: &Schema,
    draft: &mut Draft,
    entity: EntityId,
    aspect: SchemaAspectId,
    (before, after): (Option<&StoredCell>, Option<&StoredCell>),
) -> Result<(), Error> {
    if !schema.is_isolated(aspect) {
        return Ok(());
    }
    let old: BTreeSet<EntityId> = before.into_iter().flat_map(StoredCell::entities).collect();
    let new: BTreeSet<EntityId> = after.into_iter().flat_map(StoredCell::entities).collect();
    if old == new {
        return Ok(());
    }
    for &target in old.difference(&new) {
        draft.delete(isolated_ref_key(target, aspect, entity))?;
    }
    for &target in new.difference(&old) {
        draft.put(isolated_ref_key(target, aspect, entity), cell(Vec::new()))?;
    }
    Ok(())
}

/// Moves reverse-reference entries for a merged or emitted batch of aspects.
pub(crate) fn move_isolated_refs(
    schema: &Schema,
    draft: &mut Draft,
    (released, taken): (&[Held], &[Held]),
) -> Result<(), Error> {
    if !schema.has_isolated() {
        return Ok(());
    }
    let mut old = BTreeSet::new();
    for (entity, _, aspect, before) in released {
        if schema.is_isolated(*aspect) {
            for target in before.iter().flat_map(StoredCell::entities) {
                old.insert((target, *aspect, *entity));
            }
        }
    }
    let mut new = BTreeSet::new();
    for (entity, _, aspect, after) in taken {
        if schema.is_isolated(*aspect) {
            for target in after.iter().flat_map(StoredCell::entities) {
                new.insert((target, *aspect, *entity));
            }
        }
    }
    for &(target, aspect, entity) in old.difference(&new) {
        draft.delete(isolated_ref_key(target, aspect, entity))?;
    }
    for &(target, aspect, entity) in new.difference(&old) {
        draft.put(isolated_ref_key(target, aspect, entity), cell(Vec::new()))?;
    }
    Ok(())
}

/// The fields written to `aspect` of `entity` fit its declaration: a
/// record writes exactly its width, an empty cell is a single field's
/// clear tombstone, and an additive set writes one value per member.
pub fn check_shape(
    schema: &Schema,
    entity: EntityId,
    aspect: SchemaAspectId,
    fields: &StoredCell,
) -> Result<(), Error> {
    let decl = schema.aspect(aspect)?;
    if decl.table() != entity.table() {
        return Err(Error::WrongTable {
            expected: decl.table(),
            found: entity.table(),
        });
    }
    let fits = match decl.merge() {
        MergeLaw::AdditiveSet => true,
        MergeLaw::DeltaSum => fields.len() == 1,
        MergeLaw::Manual
        | MergeLaw::ThreeWay
        | MergeLaw::LastWriterWins
        | MergeLaw::PreferRicher => {
            fields.len() == decl.width() || (fields.is_empty() && decl.width() == 1)
        }
    };
    if !fits {
        return Err(Error::Shape {
            aspect,
            expected: decl.width(),
            found: fields.len(),
        });
    }
    if let Some((minimum, maximum)) = decl.counter_bounds() {
        let in_range = matches!(
            fields.inline(),
            Some([Value::Int(count)]) if (minimum..=maximum).contains(count)
        );
        if !in_range {
            return Err(Error::Invariant {
                name: "counter within its declared range",
                entity,
            });
        }
    }
    Ok(())
}

/// The entity holds at most one aspect of each exclusive group.
pub(super) fn check_entity(
    schema: &Schema,
    draft: &mut Draft,
    entity: EntityId,
    placement: DirectoryRow,
) -> Result<(), Error> {
    for group in schema.one_of() {
        let mut present = 0;
        for aspect in group {
            if draft.contains(&aspect_key(placement, entity, *aspect))? {
                present += 1;
            }
        }
        if present > 1 {
            return Err(Error::OneOf { entity });
        }
    }
    Ok(())
}

/// A written row of an isolated aspect names only entities placed in its
/// own entity's disclosure scope. Each placement is read through the
/// draft, so the fence re-proves it. A reference to an entity the branch
/// does not place is refused too: it shares no partition, and an insert
/// could later place it in any.
pub(super) fn check_isolated(
    schema: &Schema,
    draft: &mut Draft,
    key: &RowKey,
    fields: &StoredCell,
) -> Result<(), Error> {
    if !schema.is_isolated(key.aspect()) {
        return Ok(());
    }
    let Some(own) = locate(draft, key.entity())? else {
        return Ok(());
    };
    for target in fields.entities() {
        match locate(draft, target)? {
            Some(at) if at.scope == own.scope => {}
            _ => {
                return Err(Error::Law {
                    law: GraphBreach::CrossContext,
                    entity: key.entity(),
                })
            }
        }
    }
    Ok(())
}

/// Re-checks the isolated rows a departure from a scope can leave across
/// a partition: each entity of `departed` deleted or placed in another
/// scope than its base placement. On reconciled snapshots reads only each
/// departed entity's own isolated aspects and its reverse-reference range
/// (`O(log N + incoming)`); on pending (unreconciled) snapshots retains the
/// tracked directory scan until reconciliation builds full reverse markers.
pub(super) fn check_departed(
    schema: &Schema,
    draft: &mut Draft,
    departed: &BTreeSet<EntityId>,
    reconciled: bool,
) -> Result<(), Error> {
    if departed.is_empty() || !schema.has_isolated() {
        return Ok(());
    }
    let isolated = isolated_aspects(schema);
    if !reconciled {
        return check_departed_scan(schema, draft, &isolated);
    }
    for &entity in departed {
        if let Some(placement) = locate(draft, entity)? {
            check_rows_of(schema, draft, (entity, placement), &isolated)?;
        }
        let mut incoming = Vec::new();
        let range = RowKey::entity_range(Scope::Branch, SystemCluster::IsolatedRefs.id(), entity);
        draft.scan(&range, |key, _| incoming.push((key.item(), key.aspect())))?;
        for (source, aspect) in incoming {
            if let Some(placement) = locate(draft, source)? {
                let key = aspect_key(placement, source, aspect);
                if let Some(fields) = draft.get(&key)? {
                    check_isolated(schema, draft, &key, &fields)?;
                }
            }
        }
    }
    Ok(())
}

/// Tracked directory scan over all tables declaring isolated aspects, used on
/// pending (unreconciled) snapshots where pre-rollout rows lack `IsolatedRefs`.
fn check_departed_scan(
    schema: &Schema,
    draft: &mut Draft,
    isolated: &[(SchemaAspectId, TableId)],
) -> Result<(), Error> {
    let tables: BTreeSet<TableId> = isolated.iter().map(|&(_, table)| table).collect();
    for table in tables {
        let mut placed = Vec::new();
        draft.scan(&directory_range(table), |key, fields| {
            placed.push((key.entity(), fields.clone()));
        })?;
        for (entity, fields) in placed {
            let placement = DirectoryRow::decode(&fields)?;
            check_rows_of(schema, draft, (entity, placement), isolated)?;
        }
    }
    Ok(())
}

/// Checks every isolated row of the branch and rebuilds all reverse-reference
/// entries, as a program transition or reconcile must.
pub(super) fn check_every_isolated(schema: &Schema, draft: &mut Draft) -> Result<(), Error> {
    let existing = RowKey::cluster_range(Scope::Branch, SystemCluster::IsolatedRefs.id());
    let mut stale = Vec::new();
    draft.scan(&existing, |key, _| stale.push(*key))?;
    for key in stale {
        draft.delete(key)?;
    }
    let isolated = isolated_aspects(schema);
    if isolated.is_empty() {
        return Ok(());
    }
    let mut placed = Vec::new();
    let directory = RowKey::cluster_range(Scope::Branch, SystemCluster::Directory.id());
    draft.scan(&directory, |key, fields| {
        placed.push((key.entity(), fields.clone()))
    })?;
    for (entity, directory) in placed {
        let placement = DirectoryRow::decode(&directory)?;
        for (aspect, table) in &isolated {
            if *table != entity.table() {
                continue;
            }
            let key = aspect_key(placement, entity, *aspect);
            if let Some(fields) = draft.get(&key)? {
                check_isolated(schema, draft, &key, &fields)?;
                for target in fields.entities() {
                    draft.put(isolated_ref_key(target, *aspect, entity), cell(Vec::new()))?;
                }
            }
        }
    }
    Ok(())
}

/// The isolated aspects the schema declares, each with its table.
fn isolated_aspects(schema: &Schema) -> Vec<(SchemaAspectId, TableId)> {
    (schema.aspect_ids())
        .filter_map(|aspect| schema.aspect(aspect).ok())
        .filter(|decl| decl.partition() == PartitionRule::Isolated)
        .map(|decl| (decl.id(), decl.table()))
        .collect()
}

/// Checks each isolated row of one placed entity.
fn check_rows_of(
    schema: &Schema,
    draft: &mut Draft,
    (entity, placement): (EntityId, DirectoryRow),
    isolated: &[(SchemaAspectId, TableId)],
) -> Result<(), Error> {
    for (aspect, table) in isolated {
        if *table != entity.table() {
            continue;
        }
        let key = aspect_key(placement, entity, *aspect);
        if let Some(fields) = draft.get(&key)? {
            check_isolated(schema, draft, &key, &fields)?;
        }
    }
    Ok(())
}
