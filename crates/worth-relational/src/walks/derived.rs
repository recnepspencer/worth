//! Walks inside a derived producer. Every entity entered is a tracked read
//! of its directory row, and every adjacency range probed is a tracked
//! range read, recorded even when it holds no edge: adding an edge out of
//! a node that had none re-evaluates the producer, and an edge anywhere
//! the walk never looked never does.

use std::ops::RangeInclusive;

use worth_id::EntityId;

use super::{breadth_first, Adjacency, WalkDirection};
use crate::derived::{DerivedReads, Unproduced};
use crate::rows::RowKey;

struct Tracked<'a, 'r, 'g>(&'a mut DerivedReads<'r, 'g>);

impl Adjacency for Tracked<'_, '_, '_> {
    type Fault = Unproduced;

    fn scan(
        &mut self,
        range: &RangeInclusive<RowKey>,
        each: &mut dyn FnMut(EntityId),
    ) -> Result<(), Unproduced> {
        self.0
            .scan_keys(range, |key, _| each(key.item()))
            .map(|_| ())
    }

    fn admits(&mut self, entity: EntityId) -> Result<bool, Unproduced> {
        self.0.exists(entity)
    }
}

impl DerivedReads<'_, '_> {
    /// [`ReadView::walk`](crate::ReadView::walk) over the branch's rows,
    /// tracking every entity and adjacency range it reads.
    pub fn walk(
        &mut self,
        relation: u32,
        direction: WalkDirection,
        from: EntityId,
    ) -> Result<Vec<(usize, EntityId)>, Unproduced> {
        breadth_first(&mut Tracked(self), relation, direction, &[from], None)
    }

    /// [`ReadView::closure`](crate::ReadView::closure), tracked.
    pub fn closure(
        &mut self,
        relation: u32,
        direction: WalkDirection,
        roots: &[EntityId],
    ) -> Result<Vec<(usize, EntityId)>, Unproduced> {
        breadth_first(&mut Tracked(self), relation, direction, roots, None)
    }

    /// [`ReadView::reaches`](crate::ReadView::reaches), tracked.
    pub fn reaches(
        &mut self,
        relation: u32,
        from: EntityId,
        to: EntityId,
    ) -> Result<bool, Unproduced> {
        let walked = breadth_first(
            &mut Tracked(self),
            relation,
            WalkDirection::Out,
            &[from],
            Some(to),
        )?;
        Ok(walked.iter().any(|(_, entity)| *entity == to))
    }
}
