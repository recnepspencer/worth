//! Posting lists: which documents hold a term, and how many.

use crate::edit::Edit;
use crate::store::{HeapNodeStore, NodeStore};
use crate::summary::Count;
use crate::tree::PTree;

/// `(term, document)` pairs in one tree, so a term's postings are one key
/// range and its document frequency one range summary.
#[derive(Clone, Debug)]
pub struct Postings<T, N = HeapNodeStore>
where
    N: NodeStore<(T, u64), (), Count>,
{
    tree: PTree<(T, u64), (), Count, N>,
}

impl<T, N> Postings<T, N>
where
    T: Ord + Clone,
    N: NodeStore<(T, u64), (), Count> + Clone,
{
    pub fn new(store: N) -> Self {
        Self::from_tree(PTree::new(store))
    }

    /// The postings `tree` holds, such as one reopened with
    /// [`PTree::from_cold_root`].
    pub fn from_tree(tree: PTree<(T, u64), (), Count, N>) -> Self {
        Self { tree }
    }

    /// The tree underneath, for its summary and root handle.
    pub fn tree(&self) -> &PTree<(T, u64), (), Count, N> {
        &self.tree
    }

    /// Every posting, across all terms.
    pub fn len(&self) -> usize {
        self.tree.len()
    }

    pub fn is_empty(&self) -> bool {
        self.tree.is_empty()
    }

    /// The postings with `document` holding each term, in one batch.
    pub fn add(&self, document: u64, terms: impl IntoIterator<Item = T>) -> Result<Self, N::Error> {
        let edits = terms
            .into_iter()
            .map(|term| Edit::Put((term, document), ()));
        self.edit_batch(edits)
    }

    /// The postings without `document` holding each term, in one batch.
    pub fn remove(
        &self,
        document: u64,
        terms: impl IntoIterator<Item = T>,
    ) -> Result<Self, N::Error> {
        let edits = terms.into_iter().map(|term| Edit::Remove((term, document)));
        self.edit_batch(edits)
    }

    /// Apply additions and removals across documents in one descent.
    /// The last edit for each (term, document) pair wins.
    pub fn edit_batch(
        &self,
        edits: impl IntoIterator<Item = Edit<(T, u64), ()>>,
    ) -> Result<Self, N::Error> {
        self.tree.edit_batch(edits).map(Self::from_tree)
    }

    /// The postings with their unpersisted nodes persisted; see
    /// [`PTree::flush`].
    pub fn flush(&self) -> Result<Self, N::Error> {
        self.tree.flush().map(Self::from_tree)
    }

    /// How many documents hold `term`, in O(log N).
    pub fn document_frequency(&self, term: &T) -> Result<u64, N::Error> {
        let (first, last) = ((term.clone(), 0), (term.clone(), u64::MAX));
        Ok(self.tree.range_summary(&first..=&last)?.get())
    }

    /// The documents holding `term`, ascending.
    pub fn documents(&self, term: &T) -> Result<Vec<u64>, N::Error> {
        let mut documents = Vec::new();
        let range = (term.clone(), 0)..=(term.clone(), u64::MAX);
        self.tree.visit(
            range,
            |_| true,
            |(_, document), ()| documents.push(*document),
        )?;
        Ok(documents)
    }
}
