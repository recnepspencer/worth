//! Closed finite 3D bounds that stay tight beside unbounded rows.
use super::{AxisBounds, AxisEnvelope, RangeInclusion};
use worth_foundational::facade::CanonicalF64;

/// A `Copy` associative box summary for rows that may have no finite box.
///
/// A row without a finite enclosure (a curved or overflowing edge) counts in
/// [`Self::universal_count`] and leaves [`Self::finite`] alone, so it keeps its
/// subtree reachable without widening the hull of the finite rows beside it.
/// Boxes are closed: a planar or axis-aligned row of zero thickness matches.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SpatialBox3D {
    /// Hull of the rows that have a finite box.
    pub finite: AxisEnvelope<CanonicalF64, 3>,
    /// Rows that every probe must reach, saturating at `u32::MAX`.
    pub universal_count: u32,
}

impl SpatialBox3D {
    /// The identity of [`Self::combine`]; it matches no probe.
    pub const fn empty() -> Self {
        Self {
            finite: AxisEnvelope::Empty,
            universal_count: 0,
        }
    }

    /// One row that every probe must reach.
    pub const fn universal() -> Self {
        Self {
            finite: AxisEnvelope::Empty,
            universal_count: 1,
        }
    }

    /// One row enclosed by `envelope`.
    pub const fn finite(envelope: AxisEnvelope<CanonicalF64, 3>) -> Self {
        Self {
            finite: envelope,
            universal_count: 0,
        }
    }

    /// One row with closed corners. Corners that bound no finite box (NaN,
    /// infinite or reversed) are [`Self::universal`], never an empty miss.
    pub fn enclosing((min, max): AxisBounds<CanonicalF64, 3>) -> Self {
        match AxisEnvelope::from_bounds(min, max, RangeInclusion::Closed) {
            AxisEnvelope::Empty => Self::universal(),
            envelope => Self::finite(envelope),
        }
    }

    pub fn combine(self, other: Self) -> Self {
        Self {
            finite: self.finite.combine(other.finite),
            universal_count: self.universal_count.saturating_add(other.universal_count),
        }
    }

    /// Sound pruning: true whenever any combined row can touch the closed probe.
    pub fn may_overlap(self, (min, max): AxisBounds<CanonicalF64, 3>) -> bool {
        self.universal_count > 0
            || self
                .finite
                .may_overlap_bounds(min, max, RangeInclusion::Closed)
    }
}
