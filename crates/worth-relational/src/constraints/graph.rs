//! Where an entity and its edges live in the branch row space.
//!
//! An entity has a directory row naming its cluster and disclosure scope, a
//! presence row inside its cluster, and one row per aspect. An edge
//! `(from, relation, to)` is two rows: one keyed by its source, one by its
//! target, so out- and in-degrees are each one O(log N) range count.

use std::ops::RangeInclusive;

use worth_id::{EntityId, SchemaAspectId, ScopeKey};
use worth_value::Value;

use crate::rows::{cell, Cell, Draft, RowKey, Scope, SystemCluster, PRESENCE};
use crate::Error;

/// The relation kind that records a branch row's reference to a global record.
pub(crate) const RECORD_REFERENCE: u32 = u32::MAX;

/// Where an entity lives.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Placement {
    pub(crate) cluster: u64,
    pub(crate) scope: ScopeKey,
}

impl Placement {
    pub(crate) fn cell(self) -> Cell {
        cell(vec![
            Value::UInt(self.cluster),
            Value::UInt(self.scope.get()),
        ])
    }

    pub(crate) fn decode(cell: &Cell) -> Result<Self, Error> {
        match **cell {
            [Value::UInt(cluster), Value::UInt(scope)] => Ok(Self {
                cluster,
                scope: ScopeKey::new(scope),
            }),
            _ => Err(Error::Corrupt("entity directory row")),
        }
    }
}

pub(crate) fn directory_key(entity: EntityId) -> RowKey {
    RowKey::system(Scope::Branch, SystemCluster::Directory, entity, PRESENCE)
}

pub(crate) fn presence_key(placement: Placement, entity: EntityId) -> RowKey {
    RowKey::new(Scope::Branch, placement.cluster, entity, PRESENCE)
}

pub(crate) fn aspect_key(placement: Placement, entity: EntityId, aspect: SchemaAspectId) -> RowKey {
    RowKey::new(Scope::Branch, placement.cluster, entity, aspect)
}

pub(crate) fn locate(draft: &mut Draft, entity: EntityId) -> Result<Option<Placement>, Error> {
    draft
        .get(&directory_key(entity))?
        .map(|cell| Placement::decode(&cell))
        .transpose()
}

pub(crate) fn require(draft: &mut Draft, entity: EntityId) -> Result<Placement, Error> {
    locate(draft, entity)?.ok_or(Error::UnknownEntity(entity))
}

fn relation_aspect(kind: u32) -> SchemaAspectId {
    SchemaAspectId::new(kind)
}

pub(crate) fn out_key(from: EntityId, kind: u32, to: EntityId) -> RowKey {
    RowKey::system(
        Scope::Branch,
        SystemCluster::RelationOut,
        from,
        relation_aspect(kind),
    )
    .with_item(to)
}

pub(crate) fn in_key(from: EntityId, kind: u32, to: EntityId) -> RowKey {
    RowKey::system(
        Scope::Branch,
        SystemCluster::RelationIn,
        to,
        relation_aspect(kind),
    )
    .with_item(from)
}

pub(crate) fn out_range(from: EntityId, kind: u32) -> RangeInclusive<RowKey> {
    RowKey::system(
        Scope::Branch,
        SystemCluster::RelationOut,
        from,
        relation_aspect(kind),
    )
    .items_range()
}

pub(crate) fn in_range(to: EntityId, kind: u32) -> RangeInclusive<RowKey> {
    RowKey::system(
        Scope::Branch,
        SystemCluster::RelationIn,
        to,
        relation_aspect(kind),
    )
    .items_range()
}

/// Every edge row touching `entity`, out and in, of any relation.
pub(crate) fn all_edges(entity: EntityId) -> [RangeInclusive<RowKey>; 2] {
    [
        RowKey::entity_range(Scope::Branch, SystemCluster::RelationOut.id(), entity),
        RowKey::entity_range(Scope::Branch, SystemCluster::RelationIn.id(), entity),
    ]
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

/// One decoded edge row.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) struct Edge {
    pub(crate) kind: u32,
    pub(crate) from: EntityId,
    pub(crate) to: EntityId,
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

    /// The edge a reverse edge row stores, if `key` is one.
    pub(crate) fn from_in_row(key: &RowKey) -> Option<Self> {
        (key.scope() == Scope::Branch && key.cluster() == SystemCluster::RelationIn.id()).then(
            || Self {
                kind: key.aspect().get(),
                from: key.item(),
                to: key.entity(),
            },
        )
    }

    pub(crate) fn put(self, draft: &mut Draft) -> Result<(), Error> {
        draft.put(out_key(self.from, self.kind, self.to), cell(Vec::new()))?;
        draft.put(in_key(self.from, self.kind, self.to), cell(Vec::new()))
    }

    pub(crate) fn delete(self, draft: &mut Draft) -> Result<(), Error> {
        draft.delete(out_key(self.from, self.kind, self.to))?;
        draft.delete(in_key(self.from, self.kind, self.to))
    }
}
