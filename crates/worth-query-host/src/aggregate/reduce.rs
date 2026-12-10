//! The reduction a live aggregate keeps: count, sum, minimum and maximum
//! of one integer field, combined left before right in row order.

use worth_exec::{CanonicalBytes, Reduce};
use worth_id::EntityId;

/// A row's place in the reduction: its entity, in entity order.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(super) struct Row(pub(super) EntityId);

impl CanonicalBytes for Row {
    fn write_canonical(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.0.to_le_bytes());
    }
}

/// The reduction of the disclosed values of one field.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Aggregate {
    /// How many rows disclose the field.
    pub count: u64,
    /// Their sum, saturating at the bounds of `i64`.
    pub sum: i64,
    pub min: Option<i64>,
    pub max: Option<i64>,
}

#[derive(Clone, Copy)]
pub(super) struct Partial(Aggregate);

impl Partial {
    pub(super) fn answer(partial: Option<&Self>) -> Aggregate {
        partial.map(|partial| partial.0).unwrap_or_default()
    }
}

impl CanonicalBytes for Partial {
    fn write_canonical(&self, out: &mut Vec<u8>) {
        let Aggregate {
            count,
            sum,
            min,
            max,
        } = self.0;
        out.extend_from_slice(&count.to_le_bytes());
        out.extend_from_slice(&sum.to_le_bytes());
        for bound in [min, max] {
            out.extend_from_slice(&bound.unwrap_or_default().to_le_bytes());
        }
    }
}

impl Reduce<i64> for Partial {
    fn lift(value: &i64) -> Self {
        Self(Aggregate {
            count: 1,
            sum: *value,
            min: Some(*value),
            max: Some(*value),
        })
    }

    fn combine(left: &Self, right: &Self) -> Self {
        let (left, right) = (left.0, right.0);
        let bound = |a: Option<i64>, b: Option<i64>, pick: fn(i64, i64) -> i64| match (a, b) {
            (Some(a), Some(b)) => Some(pick(a, b)),
            (one, None) | (None, one) => one,
        };
        Self(Aggregate {
            count: left.count.saturating_add(right.count),
            sum: left.sum.saturating_add(right.sum),
            min: bound(left.min, right.min, i64::min),
            max: bound(left.max, right.max, i64::max),
        })
    }
}
