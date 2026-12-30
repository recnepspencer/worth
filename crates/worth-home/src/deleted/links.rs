//! A surviving field that points into a deletion is the conflict. Keeping
//! the link restores its target. Keeping the deletion takes the field from
//! that side. The landing derives both edge halves after these decisions.

use super::{Deletions, Found, Restored};
use crate::Error;
use std::collections::BTreeSet;
use worth_id::SchemaAspectId;
use worth_relational::{
    all_edges, aspect_key, directory_key, locate, named, ConflictKind, Draft, Edge, MergeConflict,
    RowKey, Side,
};

impl Deletions<'_> {
    pub(super) fn bound(&self, edge: Edge) -> Option<SchemaAspectId> {
        self.schema
            .relation(edge.kind)
            .ok()?
            .linked_field()
            .map(|(aspect, _)| aspect)
    }

    pub(super) fn settle_links(
        &self,
        rows: &mut Draft,
        keys: &BTreeSet<RowKey>,
        restored: &mut Restored,
        found: &mut Found,
    ) -> Result<(), Error> {
        let mut fields = BTreeSet::new();
        for key in keys
            .iter()
            .chain(restored.writes.iter().map(|(key, _)| key))
        {
            let id = key.entity();
            if key.bundled()
                && self
                    .schema
                    .links(id.table())
                    .iter()
                    .any(|(_, a, _)| *a == key.aspect())
            {
                fields.insert((id, key.aspect()));
            }
            // A pick or revert can meet an incoming link outside the
            // replayed delta. Its source still owns the decision.
            if !self.sides.target_descends
                && *key == directory_key(id)
                && locate(rows, id)?.is_none()
            {
                for range in all_edges(id) {
                    rows.scan(&range, |key, _| {
                        if let Some(edge) = Edge::from_row(key)
                            && edge.to == id
                            && let Some(aspect) = self.bound(edge)
                        {
                            fields.insert((edge.from, aspect));
                        }
                    })?;
                }
            }
        }
        for (id, aspect) in fields {
            let Some(at) = locate(rows, id)? else {
                continue;
            };
            let key = aspect_key(at, id, aspect);
            let Some(target) = rows.get(&key)?.as_ref().and_then(named) else {
                continue;
            };
            if self.schema.emitted(target.table()) || locate(rows, target)?.is_some() {
                continue;
            }
            let Some(side) = self.resolutions.choice(&key) else {
                found.push(MergeConflict::new(key, ConflictKind::ModifyDelete));
                continue;
            };
            let keeper = self.rows_on(side);
            if keeper.placement(target)?.is_some() {
                self.restore(rows, (target, side), restored)?;
                continue;
            }
            let chosen = match keeper.placement(id)? {
                Some(place) => keeper.get(&aspect_key(place, id, aspect))?,
                None => None,
            };
            if let Some(atom) = chosen {
                let mut cell = atom.cell().clone();
                if side == Side::Source {
                    self.remap.fields(&mut cell);
                }
                restored.put(rows, key, cell)?;
            } else {
                rows.delete(key)?;
                restored.writes.push((key, None));
            }
        }
        Ok(())
    }
}
