//! Closed intervals of two fields, stabbed by a point: each entity's
//! interval keyed by its lower bound, in the ordered key grammar, so the
//! tree's summary prunes every subtree that cannot hold the point.

use worth_id::EntityId;
use worth_ptree::{Interval, IntervalEdit, IntervalIndex, IntervalSummary};
use worth_value::Value;

use crate::pages::{Incoming, Outgoing, PageCodec, PagedTreeStore, Pages};
use crate::Error;

type Bound = Vec<u8>;
pub(super) type IntervalStore = PagedTreeStore<(Bound, EntityId), Bound, IntervalSummary<Bound>>;
pub(super) type Intervals = IntervalIndex<Bound, EntityId, IntervalStore>;

/// The interval from field `low` to field `high` of `fields`, if both are
/// orderable values of one kind and ascending.
pub(crate) fn interval_of(fields: &[Value], low: usize, high: usize) -> Option<(Bound, Bound)> {
    interval(fields.get(low)?, fields.get(high)?)
}

/// The interval two bound values span, when they are one ordered kind.
pub(crate) fn interval(lower: &Value, upper: &Value) -> Option<(Bound, Bound)> {
    let lower = Value::ordered_key(lower)?;
    let upper = Value::ordered_key(upper)?;
    (lower.first() == upper.first() && lower <= upper).then_some((lower, upper))
}

#[derive(Clone)]
pub(super) struct IntervalSlot(pub(super) Intervals);

impl IntervalSlot {
    pub(super) fn new(pages: &Pages) -> Self {
        Self(IntervalIndex::new(PagedTreeStore::over(pages)))
    }

    pub(super) fn update(
        &mut self,
        changes: impl IntoIterator<Item = (EntityId, Option<(Bound, Bound)>, Option<(Bound, Bound)>)>,
    ) -> Result<(), Error> {
        let mut edits = Vec::new();
        for (entity, before, after) in changes {
            if before == after {
                continue;
            }
            if let Some((lower, _)) = before {
                edits.push(IntervalEdit::Remove(entity, lower));
            }
            if let Some((lower, upper)) = after {
                edits.push(IntervalEdit::Put(entity, Interval::new(lower, upper)?));
            }
        }
        self.0 = self.0.edit_batch(edits)?;
        Ok(())
    }

    /// Entities whose interval contains `point`, in entity order.
    pub(super) fn stab(&self, point: &Value) -> Result<Vec<EntityId>, Error> {
        let Some(point) = Value::ordered_key(point) else {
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
