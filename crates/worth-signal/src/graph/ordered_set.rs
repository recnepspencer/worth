//! A persistent ordered set for per-branch bookkeeping: the ticks gated
//! nodes asked to be woken at, and the slots removals vacated. A fork
//! shares the set whole, and either side copies only the path to the
//! entries it changes.

use worth_ptree::{Count, Edit, HeapNodeStore, PTree};

pub(crate) struct OrderedSet<T> {
    entries: PTree<T, (), Count>,
}

impl<T> Clone for OrderedSet<T> {
    fn clone(&self) -> Self {
        Self {
            entries: self.entries.clone(),
        }
    }
}

impl<T: Ord + Clone> OrderedSet<T> {
    pub(crate) fn new() -> Self {
        Self {
            entries: PTree::new(HeapNodeStore::new()),
        }
    }

    /// The least entry.
    pub(crate) fn first(&self) -> Option<T> {
        self.iter().next()
    }

    pub(crate) fn insert(&mut self, entry: T) {
        let Ok(inserted) = self.entries.insert(entry, ());
        self.entries = inserted;
    }

    pub(crate) fn remove(&mut self, entry: T) {
        let Ok(removed) = self.entries.edit_batch([Edit::Remove(entry)]);
        self.entries = removed;
    }

    pub(crate) fn contains(&self, entry: &T) -> bool {
        let Ok(found) = self.entries.get(entry);
        found.is_some()
    }

    /// Every entry, least first.
    pub(crate) fn iter(&self) -> impl Iterator<Item = T> + '_ {
        self.entries.iter().map(|entry| {
            let Ok((entry, ())) = entry;
            entry
        })
    }
}
