//! Keeping an entity against its delete puts back all the delete took: the
//! entity's placement and authored rows, its edges, the row of each
//! identified edge, and the names they held.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use worth_id::EntityId;
use worth_relational::{
    all_edges, directory_key, locate, named, restore_name, Draft, Edge, NameHolder, RelationEdge,
    RowKey, RowSpace, Scope, Side, StoredCell,
};

use super::Deletions;
use crate::Error;

/// What a merge put back: every row written, and the side each entity was
/// taken from.
#[derive(Default)]
pub(super) struct Restored {
    pub(super) writes: Vec<(RowKey, Option<StoredCell>)>,
    pub(super) entities: BTreeMap<EntityId, Side>,
    pub(super) pending: VecDeque<(EntityId, Side)>,
    pub(super) missing: BTreeMap<RowKey, EntityId>,
    edges: BTreeSet<Edge>,
}

impl Restored {
    pub(super) fn put(
        &mut self,
        rows: &mut Draft,
        key: RowKey,
        cell: StoredCell,
    ) -> Result<(), Error> {
        rows.put(key, cell.clone())?;
        self.writes.push((key, Some(cell)));
        Ok(())
    }
}

impl Deletions<'_> {
    /// Restore one placement and its authored bundle. Enqueue dependencies
    /// on the same worklist as the restored fields. Seal rebuilds outputs.
    pub(super) fn restore(
        &self,
        rows: &mut Draft,
        (entity, side): (EntityId, Side),
        restored: &mut Restored,
    ) -> Result<(), Error> {
        let keeper = self.rows_on(side);
        let Some(at) = keeper.placement(entity)? else {
            return Ok(());
        };
        restored.entities.insert(entity, side);
        rows.place(entity, None, at)?;
        restored
            .writes
            .push((directory_key(entity), Some(at.cell())));
        let range = RowKey::entity_range(Scope::Branch, at.cluster, entity);
        keeper.scan_while(&range, |key, atom| {
            if !self.derived.contains(&key.aspect()) {
                let mut cell = atom.cell().clone();
                self.localize(side, &mut cell);
                restored.put(rows, *key, cell)?;
            }
            Ok(true)
        })?;
        self.restore_name(rows, (NameHolder::Entity(entity), side), restored)?;
        for range in all_edges(entity) {
            keeper.scan_while(&range, |key, atom| {
                if let Some(edge) = Edge::from_row(key)
                    && !self.bound(edge)
                    && !self.schema.emitted_link(edge.kind)
                    && !self.remap.is_hidden(key.item())
                    && !restored.edges.contains(&edge)
                {
                    self.restore_edge(rows, (edge, atom.cell(), side), key.item(), restored)?;
                }
                Ok(true)
            })?;
        }
        Ok(())
    }

    /// Restore independent edges with their names and identified rows.
    /// A restored source can owe its outgoing destination or its owner.
    /// An unrelated incoming edge never resurrects a deleted source.
    fn restore_edge(
        &self,
        rows: &mut Draft,
        (edge, cell, side): (Edge, &StoredCell, Side),
        other: EntityId,
        restored: &mut Restored,
    ) -> Result<(), Error> {
        let taken = match named(cell) {
            Some(row) if locate(rows, row)?.is_none() => Some(row),
            _ => None,
        };
        if let Some(row) = taken
            && self.let_go(row, side)?
        {
            return Ok(());
        }
        if !edge.references_record()
            && !self.schema.emitted(other.table())
            && locate(rows, other)?.is_none()
        {
            let owner = self.schema.relation(edge.kind).is_ok_and(|r| r.owned());
            if (other == edge.from && !owner) || self.let_go(other, side)? {
                return Ok(());
            }
            restored.pending.push_back((other, side));
        }
        restored.edges.insert(edge);
        if let Some(row) = taken {
            restored.pending.push_back((row, side));
        }
        let local = match side {
            Side::Target => edge,
            Side::Source => self.remap.edge(edge),
        };
        for half in local.keys() {
            restored.put(rows, half, cell.clone())?;
        }
        let holder = NameHolder::Relation(RelationEdge::new(edge.kind, edge.from, edge.to));
        self.restore_name(rows, (holder, side), restored)?;
        Ok(())
    }

    /// Whether the caller chose the delete of `row`, which `side` still
    /// holds, for any of its rows.
    pub(super) fn let_go(&self, row: EntityId, side: Side) -> Result<bool, Error> {
        let keeper = self.rows_on(side);
        let Some(at) = keeper.placement(row)? else {
            return Ok(false);
        };
        let chosen =
            |key: &RowKey| (self.resolutions.choice(key)).is_some_and(|chosen| chosen != side);
        let mut gone = chosen(&directory_key(row));
        let range = RowKey::entity_range(Scope::Branch, at.cluster, row);
        keeper.scan_while(&range, |key, _| {
            gone |= chosen(key);
            Ok(!gone)
        })?;
        Ok(gone)
    }

    fn restore_name(
        &self,
        rows: &mut Draft,
        (holder, side): (NameHolder, Side),
        restored: &mut Restored,
    ) -> Result<(), Error> {
        let keeper: &RowSpace = self.rows_on(side);
        let map = &|cell: &mut StoredCell| self.localize(side, cell);
        let written = restore_name(rows, keeper, map, holder, self.resolutions)?;
        restored.writes.extend(written);
        Ok(())
    }

    /// Translates the source's identities in `cell` into the target's.
    pub(super) fn localize(&self, side: Side, cell: &mut StoredCell) {
        if side == Side::Source {
            self.remap.fields(cell);
        }
    }
}
