//! Closed intervals of two fields, stabbed by a point: each entity's
//! interval keyed by its lower bound, in the ordered key grammar, so the
//! tree's summary prunes every subtree that cannot hold the point.

use worth_id::EntityId;
use worth_ptree::{Interval, IntervalIndex, IntervalSummary};
use worth_value::Value;

use super::ordered::ordered_bytes;
use crate::pages::{Incoming, Outgoing, PageCodec, PagedTreeStore, Pages};
use crate::Error;

type Bound = Vec<u8>;
pub(super) type IntervalStore =
    PagedTreeStore<(Bound, EntityId), Bound, IntervalSummary<Bound>>;
pub(super) type Intervals = IntervalIndex<Bound, EntityId, IntervalStore>;

/// The interval from field `low` to field `high` of `fields`, if both are
/// orderable values of one kind and ascending.
pub(super) fn interval_of(fields: &[Value], low: usize, high: usize) -> Option<(Bound, Bound)> {
    let lower = ordered_bytes(fields.get(low)?)?;
    let upper = ordered_bytes(fields.get(high)?)?;
    (lower.first() == upper.first() && lower <= upper).then_some((lower, upper))
}

#[derive(Clone)]
pub(super) struct IntervalSlot(pub(super) Intervals);

impl IntervalSlot {
    pub(super) fn new(pages: &Pages) -> Self {
        Self(IntervalIndex::new(PagedTreeStore::over(pages)))
    }

    /// Moves `entity` from its interval in `before` to its interval in
    /// `after`.
    pub(super) fn update(
        &mut self,
        entity: EntityId,
        before: Option<(Bound, Bound)>,
        after: Option<(Bound, Bound)>,
    ) -> Result<(), Error> {
        if before == after {
            return Ok(());
        }
        if let Some((lower, _)) = before {
            self.0 = self.0.remove(entity, lower)?;
        }
        if let Some((lower, upper)) = after {
            self.0 = self.0.insert(entity, Interval::new(lower, upper)?)?;
        }
        Ok(())
    }

    /// Entities whose interval contains `point`, in entity order.
    pub(super) fn stab(&self, point: &Value) -> Result<Vec<EntityId>, Error> {
        let Some(point) = ordered_bytes(point) else {
            return Ok(Vec::new());
        };
        let mut found = Vec::new();
        self.0.stab(&point, |entity, _, _| found.push(*entity))?;
        found.sort_unstable();
        Ok(found)
    }
}

impl PageCodec for IntervalSummary<Bound> {
    type Wire = (u64, (Option<Bound>, Option<Bound>));

    fn wire(&self, _: &mut Outgoing<'_>) -> Result<Self::Wire, Error> {
        Ok((
            self.count(),
            (self.lowest().cloned(), self.highest().cloned()),
        ))
    }

    fn unwire((count, (lowest, highest)): Self::Wire, _: &mut Incoming<'_>) -> Result<Self, Error> {
        Ok(Self::new(count, lowest, highest))
    }
}
