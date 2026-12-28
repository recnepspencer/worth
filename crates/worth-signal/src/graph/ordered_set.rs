//! A persistent ordered set for per-branch bookkeeping: the ticks gated
//! nodes asked to be woken at, the slots removals vacated, the nodes
//! hydration started since the last commit, and the readers of each row by
//! what they consumed. A fork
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

impl<T: Ord + Clone> Default for OrderedSet<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T: Ord + Clone> OrderedSet<T> {
    pub(crate) fn new() -> Self {
        Self {
            entries: PTree::new(HeapNodeStore::new()),
        }
    }

    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The least entry.
    pub(crate) fn first(&self) -> Option<T> {
        self.iter().next()
    }

    pub(crate) fn insert(&mut self, entry: T) {
        let Ok(inserted) = self.entries.insert(entry, ());
        self.entries = inserted;
    }

    /// Inserts every entry in one batch.
    pub(super) fn insert_all(&mut self, entries: impl IntoIterator<Item = T>) {
        self.edit(entries.into_iter().map(|entry| Edit::Put(entry, ())));
    }

    pub(super) fn edit(&mut self, edits: impl IntoIterator<Item = Edit<T, ()>>) {
        let Ok(edited) = self.entries.edit_batch(edits);
        self.entries = edited;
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
