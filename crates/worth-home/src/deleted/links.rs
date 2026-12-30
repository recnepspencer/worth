//! A surviving authored pointer into a deletion is a field conflict.
//! Landing derives both edge halves from the final field. Producer-owned
//! sources and targets wait for seal, including on picks and reverts.

use super::{Deletions, Restored};
use crate::Error;
use std::collections::BTreeSet;
use worth_id::EntityId;
use worth_relational::{all_edges, aspect_key, locate, named, Draft, Edge, RowKey, Side};

impl Deletions<'_> {
    pub(super) fn bound(&self, edge: Edge) -> bool {
        self.schema
            .relation(edge.kind)
            .is_ok_and(|r| r.linked_field().is_some())
    }

    /// A pick or revert can meet an incoming link outside the replayed
    /// delta. Only an authored source can contribute a field decision.
    pub(super) fn incoming(
        &self,
        rows: &mut Draft,
        target: EntityId,
        sources: &mut BTreeSet<EntityId>,
    ) -> Result<(), Error> {
        for range in all_edges(target) {
            rows.scan(&range, |key, _| {
                if let Some(edge) = Edge::from_row(key)
                    && edge.to == target
                    && !self.schema.emitted(edge.from.table())
                    && self.bound(edge)
                {
                    sources.insert(edge.from);
                }
            })?;
        }
        Ok(())
    }

    /// Check the value that will actually land. An explicit field choice
    /// can replace a dangling reference with a different deleted target.
    /// A whole row brought back by a choice already has its keeper's fields.
    pub(super) fn follow_links(
        &self,
        rows: &mut Draft,
        id: EntityId,
        restored: &mut Restored,
    ) -> Result<(), Error> {
        let links = self.schema.links(id.table());
        if links.is_empty() || self.schema.emitted(id.table()) {
            return Ok(());
        }
        let Some(at) = locate(rows, id)? else {
            return Ok(());
        };
        for &(_, aspect, _) in links {
            let key = aspect_key(at, id, aspect);
            let Some(target) = rows.get(&key)?.as_ref().and_then(named) else {
                continue;
            };
            if self.schema.emitted(target.table()) || locate(rows, target)?.is_some() {
                continue;
            }
            let (side, target) = if let Some(&side) = restored.entities.get(&id) {
                (side, target)
            } else if let Some(side) = self.resolutions.choice(&key) {
                let Some(chosen) = self.choose_link(rows, key, side, restored)? else {
                    continue;
                };
                if self.schema.emitted(chosen.table()) || locate(rows, chosen)?.is_some() {
                    continue;
                }
                (side, chosen)
            } else {
                restored.missing.insert(key, target);
                continue;
            };
            restored.missing.insert(key, target);
            if !self.let_go(target, side)? {
                restored.pending.push_back((target, side));
            }
        }
        Ok(())
    }

    fn choose_link(
        &self,
        rows: &mut Draft,
        key: RowKey,
        side: Side,
        restored: &mut Restored,
    ) -> Result<Option<EntityId>, Error> {
        let keeper = self.rows_on(side);
        let id = key.entity();
        let chosen = match keeper.placement(id)? {
            Some(at) => keeper.get(&aspect_key(at, id, key.aspect()))?,
            None => None,
        };
        let Some(atom) = chosen else {
            rows.delete(key)?;
            restored.writes.push((key, None));
            return Ok(None);
        };
        let mut cell = atom.cell().clone();
        self.localize(side, &mut cell);
        let target = named(&cell);
        if rows.get(&key)?.as_ref() != Some(&cell) {
            restored.put(rows, key, cell)?;
        }
        Ok(target)
    }
}
