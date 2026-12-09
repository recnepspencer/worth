//! Walks on a read view: an entity the audience may not see is never
//! entered, so the walk never passes through it, and neither its
//! reachability, its distance nor its existence shows in the answer. An
//! edge is seen only between two visible entities.

use std::ops::RangeInclusive;

use worth_authz::{Disclosure, RowRef, RowShape};
use worth_id::EntityId;

use super::{breadth_first, Adjacency, WalkDirection};
use crate::rows::RowKey;
use crate::view::ReadView;
use crate::Error;

struct Disclosed<'a, 'd> {
    view: &'a ReadView,
    disclosure: &'a Disclosure<'d>,
    shape: RowShape,
}

impl Adjacency for Disclosed<'_, '_> {
    type Fault = Error;

    fn scan(
        &mut self,
        range: &RangeInclusive<RowKey>,
        each: &mut dyn FnMut(EntityId),
    ) -> Result<(), Error> {
        self.view.rows().scan(range, |key, _| each(key.item()))
    }

    fn admits(&mut self, entity: EntityId) -> Result<bool, Error> {
        let Some(placement) = self.view.placement(entity)? else {
            return Ok(false);
        };
        Ok(self
            .disclosure
            .row(RowRef::new(entity, placement.scope), &self.shape)?
            .is_visible())
    }
}

impl ReadView {
    fn walked(
        &self,
        relation: u32,
        direction: WalkDirection,
        roots: &[EntityId],
        target: Option<EntityId>,
    ) -> Result<Vec<(usize, EntityId)>, Error> {
        self.schema.relation(relation)?;
        self.disclose(|disclosure| {
            let mut reader = Disclosed {
                view: self,
                disclosure,
                shape: RowShape::new([]),
            };
            breadth_first(&mut reader, relation, direction, roots, target)
        })
    }

    /// Every visible entity reachable from `from` over `relation`, `from`
    /// itself at distance 0, in canonical `(distance, EntityId)` order.
    /// Empty when `from` is not visible.
    pub fn walk(
        &self,
        relation: u32,
        direction: WalkDirection,
        from: EntityId,
    ) -> Result<Vec<(usize, EntityId)>, Error> {
        self.walked(relation, direction, &[from], None)
    }

    /// The walk from every visible root at once: each reachable entity at
    /// its distance from the nearest root.
    pub fn closure(
        &self,
        relation: u32,
        direction: WalkDirection,
        roots: &[EntityId],
    ) -> Result<Vec<(usize, EntityId)>, Error> {
        self.walked(relation, direction, roots, None)
    }

    /// Whether `to` is reachable from `from` along `relation`'s edges,
    /// through visible entities only.
    pub fn reaches(&self, relation: u32, from: EntityId, to: EntityId) -> Result<bool, Error> {
        let walked = self.walked(relation, WalkDirection::Out, &[from], Some(to))?;
        Ok(walked.iter().any(|(_, entity)| *entity == to))
    }
}
