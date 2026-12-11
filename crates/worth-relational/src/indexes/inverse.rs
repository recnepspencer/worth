//! The inverse predicate tree: registered value ranges, stabbed by a
//! written value to find exactly the predicates it can affect. It lives
//! with the process's live queries, on the heap.

use worth_ptree::{HeapNodeStore, Interval, IntervalIndex};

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
        let Ok(index) = self.0.insert(predicate, Interval::new(low, high)?);
        self.0 = index;
        Ok(())
    }

    pub(crate) fn unregister(&mut self, predicate: u64, low: i64) {
        let Ok(index) = self.0.remove(predicate, low);
        self.0 = index;
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The predicates whose range holds `value`, ascending.
    pub(crate) fn stab(&self, value: i64) -> Vec<u64> {
        let mut hit = Vec::new();
        let Ok(_) = self.0.stab(&value, |predicate, _, _| hit.push(*predicate));
        hit.sort_unstable();
        hit
    }
}
