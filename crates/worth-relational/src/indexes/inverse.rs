//! The inverse predicate tree: registered value ranges, stabbed by a
//! written value to find exactly the predicates it can affect.

use worth_ptree::{HeapNodeStore, IntervalIndex};

use crate::Error;

#[derive(Clone)]
pub(crate) struct InversePredicates(IntervalIndex<i64, u64>);

impl Default for InversePredicates {
    fn default() -> Self {
        Self(IntervalIndex::new(HeapNodeStore::new()))
    }
}

impl InversePredicates {
    pub(crate) fn register(&mut self, predicate: u64, low: i64, high: i64) -> Result<(), Error> {
        Ok(self.0.insert(predicate, low, high)?)
    }

    pub(crate) fn unregister(&mut self, predicate: u64, low: i64) {
        self.0.remove(predicate, low);
    }

    /// The predicates whose range holds `value`, ascending.
    pub(crate) fn stab(&self, value: i64) -> Vec<u64> {
        let mut hit = Vec::new();
        self.0.stab(&value, |predicate, _, _| hit.push(*predicate));
        hit.sort_unstable();
        hit
    }
}
