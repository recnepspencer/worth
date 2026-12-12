//! Process-local predicate intervals. Identifiers are supplied by the
//! registry so a hit can address its owner directly.

use worth_ptree::{HeapNodeStore, Interval, IntervalIndex};

pub(crate) struct InversePredicates<Id>(IntervalIndex<i64, Id>);

impl<Id: Copy + Ord> Default for InversePredicates<Id> {
    fn default() -> Self {
        Self(IntervalIndex::new(HeapNodeStore::new()))
    }
}

impl<Id: Copy + Ord> InversePredicates<Id> {
    pub(crate) fn register(&mut self, id: Id, interval: Interval<i64>) {
        let Ok(index) = self.0.insert(id, interval);
        self.0 = index;
    }

    pub(crate) fn unregister(&mut self, id: Id, low: i64) {
        let Ok(index) = self.0.remove(id, low);
        self.0 = index;
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(crate) fn stab(&self, value: i64, mut hit: impl FnMut(Id)) {
        let Ok(_) = self.0.stab(&value, |id, _, _| hit(*id));
    }

    /// Only fallback needs every member. The tree is its own membership list.
    pub(crate) fn members(&self) -> impl Iterator<Item = Id> + '_ {
        self.0.tree().iter().map(|entry| {
            let Ok(((_, id), _)) = entry;
            id
        })
    }
}
