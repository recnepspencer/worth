//! The hierarchical-grid spatial index of boxes: each box sits on the
//! coarsest grid level that fits it, so a giant box never widens the bounds
//! of the small boxes beside it.

use super::IndexedChange;
use crate::schema::AspectDecl;
use std::collections::BTreeMap;
use worth_id::EntityId;
use worth_ptree::{Aabb, BoxSummary, Count, Edit, GridKey, PTree, SpatialEdit, SpatialIndex};
use worth_value::Value;

use crate::pages::{PagedTreeStore, Pages};
use crate::Error;

pub(super) type GridStore = PagedTreeStore<GridKey<EntityId>, Aabb, BoxSummary>;

/// Never hash a key or fold it into a coordinate. The directory compares
/// the same complete, tagged bytes used by ordered indexes.
pub(super) fn partition(fields: &[Value]) -> Result<Vec<u8>, Error> {
    let key = fields.get(6).ok_or(Error::Schema("missing spatial key"))?;
    if !crate::rows::stays_inline(key) {
        return Err(crate::rows::key_over_budget());
    }
    key.ordered_key()
        .ok_or(Error::Schema("invalid spatial key"))
}

/// The box an aspect's first six `Int` fields describe.
pub(crate) fn aabb_of(fields: &[Value]) -> Result<Aabb, Error> {
    let [Value::Int(x), Value::Int(y), Value::Int(z), Value::Int(u), Value::Int(v), Value::Int(w), ..] =
        fields
    else {
        return Err(Error::Schema("a spatial aspect needs six integer corners"));
    };
    Ok(Aabb::new([*x, *y, *z], [*u, *v, *w])?)
}

/// Refuses a probe in integers of an index whose boxes are quantized, even
/// while that index is empty.
pub(crate) fn check_encoding(index: &AspectDecl, area: &Aabb) -> Result<(), Error> {
    if index.spatial_bounds().is_some() && !area.quantized() {
        return Err(worth_ptree::Error::MixedEncoding.into());
    }
    Ok(())
}

/// Boxes of one grid encoding.
#[derive(Clone)]
pub(super) struct GridIndex(pub(super) SpatialIndex<EntityId, GridStore>);

impl GridIndex {
    pub(super) fn new(pages: &Pages) -> Self {
        Self(SpatialIndex::new(PagedTreeStore::over(pages)))
    }

    pub(super) fn update<'a>(
        &mut self,
        changes: impl Iterator<Item = &'a IndexedChange<'a>>,
    ) -> Result<(), Error> {
        let mut edits = Vec::new();
        for change in changes {
            let entity = change.key.entity();
            let before = change.before.map(aabb_of).transpose()?;
            let after = change.after.map(aabb_of).transpose()?;
            if before != after {
                edits.extend(before.map(|old| SpatialEdit::Remove(entity, old)));
                edits.extend(after.map(|new| SpatialEdit::Put(entity, new)));
            }
        }
        self.admit(edits.iter().map(|edit| match edit {
            SpatialEdit::Put(_, area) | SpatialEdit::Remove(_, area) => area,
        }))?;
        self.0 = self.0.edit_batch(edits)?;
        Ok(())
    }

    fn admit<'a>(&self, areas: impl Iterator<Item = &'a Aabb>) -> Result<(), Error> {
        let mut held = self.0.tree().summary().bounds().map(|b| b.quantized());
        for area in areas {
            if *held.get_or_insert(area.quantized()) != area.quantized() {
                return Err(worth_ptree::Error::MixedEncoding.into());
            }
        }
        Ok(())
    }

    pub(super) fn query(&self, query: &Aabb) -> Result<Vec<EntityId>, Error> {
        self.admit(std::iter::once(query))?;
        let mut found = Vec::new();
        self.0.query(query, |entity, _| found.push(*entity))?;
        found.sort_unstable();
        Ok(found)
    }
}

type Store = PagedTreeStore<Vec<u8>, GridIndex, Count>;
pub(super) type Grids = PTree<Vec<u8>, GridIndex, Count, Store>;

/// Within one scope, retire and install each image under its own key.
/// Even a move with unchanged corners must reach both grids.
pub(super) fn update_grids<'a>(
    grids: &mut Grids,
    pages: &Pages,
    changes: impl Iterator<Item = &'a IndexedChange<'a>>,
) -> Result<(), Error> {
    let mut groups = BTreeMap::new();
    for change in changes {
        let old = change.before.map(partition).transpose()?;
        let new = change.after.map(partition).transpose()?;
        change.group(&mut groups, old, new);
    }
    let mut edits = Vec::with_capacity(groups.len());
    for (key, group) in groups {
        let mut grid = grids
            .get(&key)?
            .map_or_else(|| GridIndex::new(pages), |grid| grid.clone());
        grid.update(group.iter())?;
        edits.push(if grid.0.is_empty() {
            Edit::Remove(key)
        } else {
            Edit::Put(key, grid)
        });
    }
    *grids = grids.edit_batch(edits)?;
    Ok(())
}
