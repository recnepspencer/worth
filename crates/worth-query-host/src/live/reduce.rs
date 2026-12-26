//! An exact integer sum and a multiset of disclosed values per bucket.
use std::collections::BTreeMap;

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

/// Even u64::MAX contributions of either i64 extreme fit in i128.
#[derive(Default)]
pub(super) struct Totals {
    count: u64,
    sum: i128,
    values: BTreeMap<i64, u64>,
}

impl Totals {
    pub(super) fn insert(&mut self, value: i64) {
        self.count += 1;
        self.sum += i128::from(value);
        *self.values.entry(value).or_default() += 1;
    }

    pub(super) fn remove(&mut self, value: i64) {
        if let Some(count) = self.values.get_mut(&value) {
            *count -= 1;
            if *count == 0 {
                self.values.remove(&value);
            }
            self.count -= 1;
            self.sum -= i128::from(value);
        }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.count == 0
    }

    pub(super) fn answer(&self) -> Aggregate {
        Aggregate {
            count: self.count,
            sum: i64::try_from(self.sum).unwrap_or(if self.sum < 0 { i64::MIN } else { i64::MAX }),
            min: self.values.keys().next().copied(),
            max: self.values.keys().next_back().copied(),
        }
    }
}
