//! The hierarchical-grid spatial index of boxes: each box sits on the
//! coarsest grid level that fits it, so a giant box never widens the bounds
//! of the small boxes beside it.

use worth_id::EntityId;
use worth_ptree::{Aabb, BoxSummary, GridKey, SpatialIndex};
use worth_value::Value;

use crate::pages::{PagedTreeStore, Pages};
use crate::Error;

pub(super) type GridStore = PagedTreeStore<GridKey<EntityId>, Aabb, BoxSummary>;

/// The box an aspect's first six `Int` fields describe.
pub(crate) fn aabb_of(fields: &[Value]) -> Result<Aabb, Error> {
    let mut corners = [0i64; 6];
    for (corner, field) in corners.iter_mut().zip(fields) {
        *corner = match field {
            Value::Int(v) => *v,
            _ => {
                return Err(Error::Schema(
                    "a spatial aspect's first six fields are Int box corners",
                ))
            }
        };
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

    pub(super) fn update(
        &mut self,
        entity: EntityId,
        before: Option<&[Value]>,
        after: Option<&[Value]>,
    ) -> Result<(), Error> {
        if let Some(fields) = before {
            self.0 = self.0.remove(entity, &aabb_of(fields)?)?;
        }
        if let Some(fields) = after {
            self.0 = self.0.insert(entity, aabb_of(fields)?)?;
        }
        Ok(())
    }

    pub(super) fn query(&self, query: &Aabb) -> Result<Vec<EntityId>, Error> {
        let mut found = Vec::new();
        self.0.query(query, |entity, _| found.push(*entity))?;
        found.sort_unstable();
        Ok(found)
    }
}
