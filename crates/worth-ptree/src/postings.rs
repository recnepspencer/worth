//! Posting lists: which documents hold a term, and how many.

use crate::node::{HeapNodeStore, NodeStore};
use crate::summary::Count;
use crate::tree::PTree;

/// `(term, document)` pairs in one tree, so a term's postings are one key
/// range and its document frequency one range summary.
#[derive(Clone, Debug)]
pub struct Postings<T, N = HeapNodeStore> {
    tree: PTree<(T, u64), (), Count, N>,
}

impl<T, N> Postings<T, N>
where
    T: Ord + Clone,
    N: NodeStore<(T, u64), (), Count>,
{
    pub fn new(store: N) -> Self {
        Self {
            tree: PTree::new(store),
        }
    }

    /// Every posting, across all terms.
    pub fn len(&self) -> usize {
        self.tree.len()
    }

    pub fn is_empty(&self) -> bool {
        self.tree.is_empty()
    }

    /// Records that `document` holds each term, in one batch.
    pub fn add(&mut self, document: u64, terms: impl IntoIterator<Item = T>) {
        let edits = terms
            .into_iter()
            .map(|term| crate::Edit::Put((term, document), ()));
        self.tree.edit_batch(edits);
    }

    /// Forgets that `document` holds each term, in one batch.
    pub fn remove(&mut self, document: u64, terms: impl IntoIterator<Item = T>) {
        let edits = terms
            .into_iter()
            .map(|term| crate::Edit::Remove((term, document)));
        self.tree.edit_batch(edits);
    }

    /// How many documents hold `term`, in O(log N).
    pub fn document_frequency(&self, term: &T) -> u64 {
        let (first, last) = ((term.clone(), 0), (term.clone(), u64::MAX));
        self.tree.range_summary(&first..=&last).get()
    }

    /// The documents holding `term`, ascending.
    pub fn documents(&self, term: &T) -> Vec<u64> {
        let mut documents = Vec::new();
        let range = (term.clone(), 0)..=(term.clone(), u64::MAX);
        self.tree.visit(
            range,
            |_| true,
            |(_, document), ()| documents.push(*document),
        );
        documents
    }
}
