//! Keeping an entity against its delete puts back all the delete took: the
//! entity's placement and authored rows, its edges, the row of each
//! identified edge, and the names they held.

use std::collections::BTreeMap;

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
    /// Puts `entity` back as `side` holds it: its placement, every row of
    /// its entity range but its derived outputs, its name, and each independent edge
    /// whose other endpoint the merge keeps, with the row an identified
    /// edge follows. Outputs stay as the target holds them, never merged:
    /// the seal settles them from the rows restored, moving their unique
    /// claims with every other output's.
    pub(super) fn restore(
        &self,
        rows: &mut Draft,
        (entity, side): (EntityId, Side),
        restored: &mut Restored,
    ) -> Result<(), Error> {
        let keeper = self.rows_on(side);
        let mut owed = vec![entity];
        while let Some(entity) = owed.pop() {
            if restored.entities.contains_key(&entity) {
                continue;
            }
            let Some(at) = keeper.placement(entity)? else {
                continue;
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
                        && self.stands_with(rows, edge, key)?
                    {
                        owed.extend(self.restore_edge(
                            rows,
                            (edge, atom.cell(), side),
                            restored,
                        )?);
                    }
                    Ok(true)
                })?;
            }
        }
        Ok(())
    }

    /// Whether `edge`, whose half `key` names its other endpoint, comes
    /// back with the endpoint restored: that endpoint is kept too, or is a
    /// home record, which no branch places.
    fn stands_with(&self, rows: &mut Draft, edge: Edge, key: &RowKey) -> Result<bool, Error> {
        let other = key.item();
        Ok(self.bound(edge).is_none()
            && !self.schema.emitted_link(edge.kind)
            && !self.remap.is_hidden(other)
            && (edge.references_record()
                || self.schema.emitted(other.table())
                || locate(rows, other)?.is_some()))
    }

    /// Puts `edge` back with its name. Answers the row it follows when the
    /// delete took that too. An edge whose row the caller let go stays gone.
    fn restore_edge(
        &self,
        rows: &mut Draft,
        (edge, cell, side): (Edge, &StoredCell, Side),
        restored: &mut Restored,
    ) -> Result<Option<EntityId>, Error> {
        let taken = match named(cell) {
            Some(row) if locate(rows, row)?.is_none() => Some(row),
            _ => None,
        };
        if let Some(row) = taken
            && self.let_go(row, side)?
        {
            return Ok(None);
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
        Ok(taken)
    }

    /// Whether the caller chose the delete of `row`, which `side` still
    /// holds, for any of its rows.
    fn let_go(&self, row: EntityId, side: Side) -> Result<bool, Error> {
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
    fn localize(&self, side: Side, cell: &mut StoredCell) {
        if side == Side::Source {
            self.remap.fields(cell);
        }
    }
}
