//! Walks inside a derived producer. Every entity entered is a tracked read
//! of its directory row, and every adjacency range probed is a tracked
//! range read, recorded even when it holds no edge: adding an edge out of
//! a node that had none re-evaluates the producer, and an edge anywhere
//! the walk never looked never does. A walk enters only entities
//! disclosed with the producer's subject.

use std::ops::RangeInclusive;

use worth_id::EntityId;

use super::{breadth_first, Adjacency, WalkDirection, WalkLimit};
use crate::rows::{RowKey, SystemCluster};
use crate::schema::{DerivedReads, Unproduced};

struct Tracked<'a, 'r, 'g>(&'a mut DerivedReads<'r, 'g>);

impl Adjacency for Tracked<'_, '_, '_> {
    type Fault = Unproduced;

    fn scan(
        &mut self,
        range: &RangeInclusive<RowKey>,
        each: &mut dyn FnMut(EntityId),
    ) -> Result<(), Unproduced> {
        let key = range.start();
        let direction = if key.cluster() == SystemCluster::RelationOut.id() {
            WalkDirection::Out
        } else {
            WalkDirection::In
        };
        self.0
            .check_link_order(key.aspect().get(), direction, Some(key.entity()))?;
        self.0
            .scan_keys(range, |key, _| each(key.item()))
            .map(|_| ())
    }

    /// An entity outside the subject's co-disclosure class reads as absent,
    /// so the walk never enters it, and never reads past it.
    fn admits(&mut self, entity: EntityId) -> Result<bool, Unproduced> {
        self.0.exists(entity)
    }
}

impl DerivedReads<'_, '_> {
    /// Only the adjacent rows, including a self-edge. Records the
    /// adjacency range even when the last edge disappears.
    pub fn neighbors(
        &mut self,
        relation: u32,
        direction: WalkDirection,
        from: EntityId,
    ) -> Result<Vec<EntityId>, Unproduced> {
        self.check_link_order(relation, direction, None)?;
        let found = super::adjacent(&mut Tracked(self), (relation, direction), from, usize::MAX)?;
        Ok(found.into_steps().into_iter().map(|(_, id)| id).collect())
    }

    /// [`ReadView::walk`](crate::ReadView::walk) from `from` over the
    /// branch's rows, unbounded, tracking every entity and adjacency range
    /// it reads.
    pub fn walk(
        &mut self,
        relation: u32,
        direction: WalkDirection,
        from: EntityId,
    ) -> Result<Vec<(usize, EntityId)>, Unproduced> {
        self.closure(relation, direction, &[from])
    }

    /// [`ReadView::walk`](crate::ReadView::walk) from every one of
    /// `roots` at once, unbounded, tracked.
    pub fn closure(
        &mut self,
        relation: u32,
        direction: WalkDirection,
        roots: &[EntityId],
    ) -> Result<Vec<(usize, EntityId)>, Unproduced> {
        self.check_link_order(relation, direction, None)?;
        let every = (WalkLimit::UNBOUNDED, None);
        let walked = breadth_first(&mut Tracked(self), (relation, direction), roots, every)?;
        Ok(walked.into_steps())
    }

    /// [`ReadView::reaches`](crate::ReadView::reaches), tracked.
    pub fn reaches(
        &mut self,
        relation: u32,
        from: EntityId,
        to: EntityId,
    ) -> Result<bool, Unproduced> {
        self.check_link_order(relation, WalkDirection::Out, None)?;
        let out = (relation, WalkDirection::Out);
        let stop = (WalkLimit::UNBOUNDED, Some(to));
        let walked = breadth_first(&mut Tracked(self), out, &[from], stop)?;
        Ok(walked.steps().iter().any(|(_, entity)| *entity == to))
    }
}
