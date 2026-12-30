//! Where an entity and its edges live in the branch row space.
//!
//! An entity has a directory row naming its cluster and disclosure scope, a
//! presence row inside its cluster, and one row per aspect. An edge
//! `(from, relation, to)` is two rows: one keyed by its source, one by its
//! target, so out- and in-degrees are each one O(log N) range count.

use std::ops::RangeInclusive;
use std::sync::Arc;

use worth_id::{Derivation, Domain, EntityId, SchemaAspectId, TableId};

use worth_value::Value;

use super::{
    cell, DirectoryRow, Draft, RowChange, RowKey, RowSpace, Scope, StoredCell, SystemCluster,
    PRESENCE,
};
use crate::Error;

/// The relation kind that records a branch row's reference to a global record.
pub(crate) const RECORD_REFERENCE: u32 = u32::MAX;

/// The shared address for insertion and disclosed lookup.
pub fn class_child_id(table: TableId, owner: EntityId, key: &[u8]) -> EntityId {
    let slot = Derivation::new(Domain::KeyedClassChild)
        .fixed(&table.get().to_le_bytes())
        .fixed(&owner.to_le_bytes())
        .framed(key)
        .slot();
    EntityId::new(table, slot, 0)
}

pub fn directory_key(entity: EntityId) -> RowKey {
    RowKey::system(SystemCluster::Directory, entity, PRESENCE)
}

/// The directory rows of every entity of `table`, in entity order: the one
/// range that places all of them, whichever cluster holds each.
pub(crate) fn directory_range(table: TableId) -> RangeInclusive<RowKey> {
    directory_key(EntityId::new(table, 0, 0))
        ..=directory_key(EntityId::new(table, u64::MAX, u32::MAX))
}

pub(crate) fn presence_key(placement: DirectoryRow, entity: EntityId) -> RowKey {
    RowKey::new(Scope::Branch, placement.cluster, entity, PRESENCE)
}

pub fn aspect_key(placement: DirectoryRow, entity: EntityId, aspect: SchemaAspectId) -> RowKey {
    RowKey::new(Scope::Branch, placement.cluster, entity, aspect)
}

impl RowSpace {
    /// The placement in this immutable root, absent on one side of a
    /// birth or deletion. Callers must disclose through that side's fence.
    pub fn placement(&self, entity: EntityId) -> Result<Option<DirectoryRow>, Error> {
        self.get(&directory_key(entity))?
            .map(|row| DirectoryRow::decode(row.cell()))
            .transpose()
    }
}

pub fn locate(draft: &mut Draft, entity: EntityId) -> Result<Option<DirectoryRow>, Error> {
    draft
        .get(&directory_key(entity))?
        .map(|cell| DirectoryRow::decode(&cell))
        .transpose()
}

pub(crate) fn require(draft: &mut Draft, entity: EntityId) -> Result<DirectoryRow, Error> {
    locate(draft, entity)?.ok_or(Error::UnknownEntity(entity))
}

impl Draft {
    /// The same placement and point dependencies for a worker and the writer.
    pub(crate) fn aspect_cell(
        &mut self,
        entity: EntityId,
        aspect: SchemaAspectId,
    ) -> Result<Option<Vec<Value>>, Error> {
        let placement = require(self, entity)?;
        let fields = self.values(&aspect_key(placement, entity, aspect))?;
        Ok(fields.map(|fields| fields.to_vec()))
    }

    /// The values at `key`, each spilled field read from its blob.
    pub(crate) fn values(&mut self, key: &RowKey) -> Result<Option<Arc<[Value]>>, Error> {
        let fields = self.get(key)?;
        let fields = fields.map(|fields| fields.materialize(self.base().pages()));
        fields.transpose()
    }

    /// Write the placement and establish presence only on entry to a cluster.
    pub fn place(
        &mut self,
        entity: EntityId,
        old: Option<DirectoryRow>,
        new: DirectoryRow,
    ) -> Result<(), Error> {
        self.put(directory_key(entity), new.cell())?;
        if old.is_none_or(|row| row.cluster != new.cluster) {
            self.put(presence_key(new, entity), cell(Vec::new()))?;
        }
        Ok(())
    }

    /// Snapshot the rows before removing or rekeying their cluster keys.
    pub(crate) fn entity_rows(
        &mut self,
        entity: EntityId,
        placement: DirectoryRow,
    ) -> Result<Vec<(RowKey, StoredCell)>, Error> {
        let range = RowKey::entity_range(Scope::Branch, placement.cluster, entity);
        let mut rows = Vec::new();
        self.scan(&range, |key, fields| rows.push((*key, fields.clone())))?;
        Ok(rows)
    }
}

fn relation_aspect(kind: u32) -> SchemaAspectId {
    SchemaAspectId::new(kind)
}

pub(crate) fn out_key(from: EntityId, kind: u32, to: EntityId) -> RowKey {
    RowKey::system(SystemCluster::RelationOut, from, relation_aspect(kind)).with_item(to)
}

pub(crate) fn in_key(from: EntityId, kind: u32, to: EntityId) -> RowKey {
    RowKey::system(SystemCluster::RelationIn, to, relation_aspect(kind)).with_item(from)
}

pub(crate) fn out_range(from: EntityId, kind: u32) -> RangeInclusive<RowKey> {
    RowKey::system(SystemCluster::RelationOut, from, relation_aspect(kind)).items_range()
}

pub(crate) fn in_range(to: EntityId, kind: u32) -> RangeInclusive<RowKey> {
    RowKey::system(SystemCluster::RelationIn, to, relation_aspect(kind)).items_range()
}

/// Every edge row touching `entity`, out and in, of any relation.
pub fn all_edges(entity: EntityId) -> [RangeInclusive<RowKey>; 2] {
    [
        RowKey::entity_range(Scope::Branch, SystemCluster::RelationOut.id(), entity),
        RowKey::entity_range(Scope::Branch, SystemCluster::RelationIn.id(), entity),
    ]
}

/// Every incident edge, read through the transaction's range fence.
pub(crate) fn incident(draft: &mut Draft, entity: EntityId) -> Result<Vec<Edge>, Error> {
    let mut edges = Vec::new();
    for range in all_edges(entity) {
        draft.scan(&range, |key, _| edges.extend(Edge::from_row(key)))?;
    }
    Ok(edges)
}

/// The targets of `from`'s `kind` edges.
pub(crate) fn targets(
    draft: &mut Draft,
    from: EntityId,
    kind: u32,
) -> Result<Vec<EntityId>, Error> {
    let mut found = Vec::new();
    draft.scan(&out_range(from, kind), |key, _| found.push(key.item()))?;
    Ok(found)
}

/// The sources of `kind` edges arriving at `to`.
pub(crate) fn sources(draft: &mut Draft, to: EntityId, kind: u32) -> Result<Vec<EntityId>, Error> {
    let mut found = Vec::new();
    draft.scan(&in_range(to, kind), |key, _| found.push(key.item()))?;
    Ok(found)
}

/// The row an identified edge's half names in `fields`, if any.
pub fn named(fields: &StoredCell) -> Option<EntityId> {
    match fields.inline() {
        Some([Value::Entity(row)]) => Some(*row),
        _ => None,
    }
}

/// One decoded edge row.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
// v2-guard: plain-data
pub struct Edge {
    pub kind: u32,
    pub from: EntityId,
    pub to: EntityId,
}

impl Edge {
    /// The edge a forward edge row stores, if `key` is one.
    pub(crate) fn from_out_row(key: &RowKey) -> Option<Self> {
        (key.scope() == Scope::Branch && key.cluster() == SystemCluster::RelationOut.id()).then(
            || Self {
                kind: key.aspect().get(),
                from: key.entity(),
                to: key.item(),
            },
        )
    }

    /// The edge an edge row of either direction stores, if `key` is one.
    pub fn from_row(key: &RowKey) -> Option<Self> {
        Self::from_out_row(key).or_else(|| Self::from_in_row(key))
    }

    /// Both edge halves and the source-keyed name index follow the
    /// same endpoint authority.
    pub fn from_row_or_name(key: &RowKey) -> Option<Self> {
        Self::from_row(key).or_else(|| {
            (key.scope() == Scope::Branch && key.cluster() == SystemCluster::EdgeNames.id()).then(
                || Self {
                    kind: key.aspect().get(),
                    from: key.entity(),
                    to: key.item(),
                },
            )
        })
    }

    /// The edge a reverse edge row stores, if `key` is one.
    fn from_in_row(key: &RowKey) -> Option<Self> {
        (key.scope() == Scope::Branch && key.cluster() == SystemCluster::RelationIn.id()).then(
            || Self {
                kind: key.aspect().get(),
                from: key.item(),
                to: key.entity(),
            },
        )
    }

    /// Whether it is a branch row's reference to a home record, which no
    /// branch places, rather than a relation between two entities.
    pub fn references_record(self) -> bool {
        self.kind == RECORD_REFERENCE
    }

    /// Both halves' keys: the forward one, then the reverse one.
    pub fn keys(self) -> [RowKey; 2] {
        [
            out_key(self.from, self.kind, self.to),
            in_key(self.from, self.kind, self.to),
        ]
    }

    pub(crate) fn put(self, draft: &mut Draft) -> Result<(), Error> {
        self.put_cell(draft, cell(Vec::new()))
    }

    /// Puts both halves holding `fields`: empty, or the one row an
    /// identified edge follows.
    pub(crate) fn put_cell(self, draft: &mut Draft, fields: StoredCell) -> Result<(), Error> {
        draft.put(out_key(self.from, self.kind, self.to), fields.clone())?;
        draft.put(in_key(self.from, self.kind, self.to), fields)
    }

    /// The row an identified edge follows, as its forward half names it;
    /// `None` when the edge is absent or names no row.
    pub fn row(self, draft: &mut Draft) -> Result<Option<EntityId>, Error> {
        Ok(draft
            .get(&out_key(self.from, self.kind, self.to))?
            .and_then(|fields| named(&fields)))
    }

    pub fn delete(self, draft: &mut Draft) -> Result<(), Error> {
        draft.delete(out_key(self.from, self.kind, self.to))?;
        draft.delete(in_key(self.from, self.kind, self.to))
    }
}

impl RowChange {
    /// A directory replacement that changes an existing placement.
    pub(crate) fn relocation(&self) -> Result<Option<(DirectoryRow, DirectoryRow)>, Error> {
        if self.key == directory_key(self.key.entity())
            && let (Some(before), Some(after)) = (&self.before, &self.after)
        {
            let old = DirectoryRow::decode(before.cell())?;
            let new = DirectoryRow::decode(after)?;
            return Ok((old != new).then_some((old, new)));
        }
        Ok(None)
    }
}

/// Unwritten aspects whose scope changed. A cluster rekey already
/// supplies removals and insertions. Within one cluster only the
/// directory changes, so scope-sensitive consumers need these rows too.
pub(crate) fn scope_updates(
    before: &RowSpace,
    changes: &[RowChange],
    watches: impl Fn(&RowKey) -> bool,
) -> Result<Vec<RowChange>, Error> {
    let mut extra = Vec::new();
    let mut written = None;
    for change in changes {
        let Some((old, new)) = change.relocation()? else {
            continue;
        };
        if old.cluster != new.cluster {
            continue;
        }
        let keys = written.get_or_insert_with(|| {
            changes
                .iter()
                .map(|change| change.key)
                .collect::<std::collections::BTreeSet<_>>()
        });
        let range = RowKey::entity_range(Scope::Branch, old.cluster, change.key.entity());
        before.scan(&range, |key, row| {
            if watches(key) && !keys.contains(key) {
                extra.push(RowChange {
                    key: *key,
                    before: Some(row.clone()),
                    after: Some(row.cell().clone()),
                    phase: change.phase,
                });
            }
        })?;
    }
    Ok(extra)
}

impl RowSpace {
    /// Read just the bound owner slot, never the foreign payload.
    pub(crate) fn pick_owner(
        &self,
        id: worth_id::EntityId,
        link: worth_id::SchemaAspectId,
    ) -> Result<Option<worth_id::EntityId>, crate::Error> {
        let Some(at) = self.placement(id)? else {
            return Ok(None);
        };
        let Some(cell) = self.get(&super::aspect_key(at, id, link))? else {
            return Ok(None);
        };
        Ok(match cell.cell().fields()? {
            [worth_value::Value::Entity(owner)] => Some(*owner),
            _ => None,
        })
    }
}
