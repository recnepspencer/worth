use super::{AxisEnvelope, OrderedCoordinate, RangeInclusion, StockIndexDenial};
use std::cmp::Ordering;
use std::marker::PhantomData;

pub type AxisBounds<C, const D: usize> = ([C; D], [C; D]);

/// Stock AABB domain with sparse source rows and an explicit endpoint policy.
#[derive(Clone, Copy, Debug)]
pub struct AxisBoxDomain<C, const D: usize> {
    inclusion: RangeInclusion,
    coordinate: PhantomData<fn() -> C>,
}

/// Stock interval domain over the same one-axis inclusion and envelope rules.
pub type Interval1DDomain<C> = AxisBoxDomain<C, 1>;

impl<C: OrderedCoordinate, const D: usize> AxisBoxDomain<C, D> {
    pub const fn new(inclusion: RangeInclusion) -> Self {
        Self {
            inclusion,
            coordinate: PhantomData,
        }
    }

    pub fn compare_rows(
        &self,
        left: Option<AxisBounds<C, D>>,
        right: Option<AxisBounds<C, D>>,
    ) -> Ordering {
        AxisEnvelope::row_cmp(left, right)
    }

    pub fn envelope(&self, row: Option<AxisBounds<C, D>>) -> AxisEnvelope<C, D> {
        AxisEnvelope::from_row_bounds(row, self.inclusion)
    }

    pub fn validate_probe(&self, (min, max): AxisBounds<C, D>) -> Result<(), StockIndexDenial> {
        if AxisEnvelope::bounds_valid(min, max, self.inclusion) {
            Ok(())
        } else {
            Err(StockIndexDenial::InvalidProbeBounds)
        }
    }

    pub fn may_overlap(&self, summary: AxisEnvelope<C, D>, (min, max): AxisBounds<C, D>) -> bool {
        summary.may_overlap_bounds(min, max, self.inclusion)
    }

    pub fn matches(&self, row: Option<AxisBounds<C, D>>, (min, max): AxisBounds<C, D>) -> bool {
        row.is_some_and(|(lo, hi)| AxisEnvelope::bounds_overlap(lo, hi, min, max, self.inclusion))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stock_axes_share_sparse_interval_and_closed_box_semantics() {
        let strict = Interval1DDomain::<u64>::new(RangeInclusion::HalfOpen);
        assert!(!strict.matches(Some(([1], [2])), ([2], [3])));
        assert_eq!(strict.envelope(None), AxisEnvelope::Empty);
        assert!(strict.validate_probe(([2], [2])).is_err());

        let closed = Interval1DDomain::<u64>::new(RangeInclusion::Closed);
        assert!(closed.matches(Some(([1], [2])), ([2], [3])));
        assert!(closed.validate_probe(([2], [2])).is_ok());

        let boxes = AxisBoxDomain::<i64, 4>::new(RangeInclusion::Closed);
        let row = Some(([-1, -2, -3, -4], [1, 2, 3, 4]));
        assert!(boxes.matches(row, ([0, 0, 0, 4], [9; 4])));
        assert!(!boxes.may_overlap(boxes.envelope(row), ([0, 0, 0, 5], [9; 4])));
        assert!(!boxes.matches(None, ([0; 4], [9; 4])));
    }
}

/// Stable slot and optional corners in the native box index's sorted key space.
#[derive(Clone, Copy, Debug)]
pub struct AxisBoxKey<C: OrderedCoordinate, const D: usize> {
    pub slot: u64,
    pub bounds: Option<AxisBounds<C, D>>,
}

impl<C: OrderedCoordinate, const D: usize> Ord for AxisBoxKey<C, D> {
    fn cmp(&self, other: &Self) -> Ordering {
        self.slot.cmp(&other.slot)
    }
}

impl<C: OrderedCoordinate, const D: usize> PartialOrd for AxisBoxKey<C, D> {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl<C: OrderedCoordinate, const D: usize> Eq for AxisBoxKey<C, D> {}
impl<C: OrderedCoordinate, const D: usize> PartialEq for AxisBoxKey<C, D> {
    fn eq(&self, other: &Self) -> bool {
        self.slot == other.slot
    }
}

impl<C: OrderedCoordinate, const D: usize> crate::RelationalAugmentedIndexDomain<AxisBoxKey<C, D>>
    for AxisBoxDomain<C, D>
{
    type Summary = AxisEnvelope<C, D>;

    fn compare(
        &self,
        left: AxisBoxKey<C, D>,
        right: AxisBoxKey<C, D>,
        work: &worth_execution::ExecutionWorkLoan,
    ) -> Result<Ordering, worth_execution::ExecutionWorkLoanDenial> {
        work.checkpoint(D as u64)?;
        Ok(self.compare_rows(left.bounds, right.bounds))
    }

    fn source_summary(&self, key: AxisBoxKey<C, D>) -> Self::Summary {
        self.envelope(key.bounds)
    }

    fn combine(&self, left: &Self::Summary, right: &Self::Summary) -> Self::Summary {
        left.combine(*right)
    }
}
