//! The hierarchical-grid spatial index of boxes: each box sits on the
//! coarsest grid level that fits it, so a giant box never widens the bounds
//! of the small boxes beside it.

use worth_id::EntityId;
use worth_ptree::{Aabb, BoxSummary, GridKey, SpatialEdit, SpatialIndex};
use worth_value::Value;

use crate::pages::{PagedTreeStore, Pages};
use crate::Error;

pub(super) type GridStore = PagedTreeStore<GridKey<EntityId>, Aabb, BoxSummary>;

/// The box an aspect's first six `Int` fields describe.
pub(crate) fn aabb_of(fields: &[Value]) -> Result<Aabb, Error> {
    let Some(fields) = fields.first_chunk::<6>() else {
        return Err(Error::Schema("a spatial aspect needs six box corners"));
    };
    let mut corners = [0i64; 6];
    for (corner, field) in corners.iter_mut().zip(fields) {
        let Value::Int(v) = field else {
            return Err(Error::Schema(
                "a spatial aspect's first six fields are Int box corners",
            ));
        };
        *corner = *v;
    }
    Ok(Aabb::new(
        [corners[0], corners[1], corners[2]],
        [corners[3], corners[4], corners[5]],
    )?)
}

#[derive(Clone)]
pub(super) struct GridIndex(pub(super) SpatialIndex<EntityId, GridStore>);

impl GridIndex {
    pub(super) fn new(pages: &Pages) -> Self {
        Self(SpatialIndex::new(PagedTreeStore::over(pages)))
    }

    pub(super) fn update<'a>(
        &mut self,
        changes: impl IntoIterator<Item = (EntityId, Option<&'a [Value]>, Option<&'a [Value]>)>,
    ) -> Result<(), Error> {
        let mut edits = Vec::new();
        for (entity, before, after) in changes {
            let before = before.map(aabb_of).transpose()?;
            let after = after.map(aabb_of).transpose()?;
            if before == after {
                continue;
            }
            if let Some(old) = before {
                edits.push(SpatialEdit::Remove(entity, old));
            }
            if let Some(new) = after {
                edits.push(SpatialEdit::Put(entity, new));
            }
        }
        self.0 = self.0.edit_batch(edits)?;
        Ok(())
    }

    pub(super) fn query(&self, query: &Aabb) -> Result<Vec<EntityId>, Error> {
        let mut found = Vec::new();
        self.0.query(query, |entity, _| found.push(*entity))?;
        found.sort_unstable();
        Ok(found)
    }
}
