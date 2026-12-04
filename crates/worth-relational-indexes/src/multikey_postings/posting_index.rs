//! Block-partitioned ordered `(Key, RowId)` posting-list index with incremental
//! delta maintenance (`proofs/lean/managed_multikey_index/ManagedMultikeyIndex/PostingList.lean`
//! and `PostingDelta.lean`).
use im::OrdMap;
use serde::{Deserialize, Serialize};
use std::ops::Bound;
use std::sync::Arc;

use super::bm25_topk::{Bm25BlockSummary, Bm25CorpusStats};
use super::canonical_emit::canonicalize_emit;
use super::posting_tree::PostingTree;

/// Maximum postings held in one leaf posting block before splitting.
pub const POSTING_BLOCK_SIZE: usize = 32;

/// One row's posting entry inside a key's ordered posting list.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
pub struct PostingEntry<R> {
    pub row_id: R,
    pub tf: u64,
    pub doc_len: u64,
}

/// One ordered block of postings for a single key, carrying its bounded
/// `Copy + Eq` BM25 summary (`max_tf`, `min_doc_len`, `doc_count`).
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct PostingBlock<R> {
    pub entries: Vec<PostingEntry<R>>,
    pub summary: Bm25BlockSummary,
}

impl<R: Copy + Ord> PostingBlock<R> {
    pub fn from_entries(entries: Vec<PostingEntry<R>>) -> Self {
        let summary = summarize_entries(&entries);
        Self { entries, summary }
    }
}

/// Summarizes a slice of posting entries into a bounded `Copy + Eq` block summary.
pub fn summarize_entries<R>(entries: &[PostingEntry<R>]) -> Bm25BlockSummary {
    if entries.is_empty() {
        return Bm25BlockSummary::default();
    }
    let mut max_tf = 0u64;
    let mut min_doc_len = u64::MAX;
    for entry in entries {
        if entry.tf > max_tf {
            max_tf = entry.tf;
        }
        if entry.doc_len < min_doc_len {
            min_doc_len = entry.doc_len;
        }
    }
    Bm25BlockSummary {
        max_tf,
        min_doc_len,
        doc_count: entries.len() as u64,
    }
}

/// Per-row document metadata retained for dynamic corpus-stat maintenance.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct RowDocMeta {
    pub doc_len: u64,
}

/// Posting blocks and document statistics for one complete, disclosed Source image.
/// The complete index has no `Clone` implementation. An edit starts by sharing
/// the immutable roots, then copies only the paths to changed leaves.
#[derive(Debug)]
pub struct MultikeyPostingIndex<K: Ord + Clone, R: Copy + Ord> {
    pub(super) postings: OrdMap<K, Arc<PostingTree<R>>>,
    pub(super) docs: OrdMap<R, RowDocMeta>,
    pub(super) total_doc_len: u128,
}

impl<K: Ord + Clone, R: Copy + Ord> Default for MultikeyPostingIndex<K, R> {
    fn default() -> Self {
        Self::new()
    }
}

impl<K: Ord + Clone, R: Copy + Ord> MultikeyPostingIndex<K, R> {
    pub fn new() -> Self {
        Self {
            postings: OrdMap::new(),
            docs: OrdMap::new(),
            total_doc_len: 0,
        }
    }

    /// Share the roots with a retained snapshot, without visiting a posting or document.
    pub fn edit(&self) -> Self {
        Self {
            postings: self.postings.clone(),
            docs: self.docs.clone(),
            total_doc_len: self.total_doc_len,
        }
    }

    pub fn doc_count(&self) -> usize {
        self.docs.len()
    }

    pub fn key_count(&self) -> usize {
        self.postings.len()
    }

    pub fn doc_meta(&self, row_id: R) -> Option<RowDocMeta> {
        self.docs.get(&row_id).copied()
    }

    pub fn corpus_stats(&self) -> Bm25CorpusStats {
        let total_docs = self.docs.len() as u64;
        let avg_doc_len = self
            .total_doc_len
            .checked_div(u128::from(total_docs))
            .unwrap_or(0) as u64;
        Bm25CorpusStats {
            total_docs,
            avg_doc_len,
        }
    }

    pub fn document_frequency(&self, key: &K) -> usize {
        self.postings
            .get(key)
            .map_or(0, |root| root.summary.doc_count as usize)
    }

    pub fn blocks_for_key<'a>(&'a self, key: &K) -> impl Iterator<Item = &'a PostingBlock<R>> {
        self.postings
            .get(key)
            .into_iter()
            .flat_map(|root| root.blocks())
    }

    pub(super) fn key_blocks<'a>(
        &'a self,
        bounds: (Bound<&K>, Bound<&K>),
    ) -> impl Iterator<Item = (&'a K, impl Iterator<Item = &'a PostingBlock<R>>)> {
        self.postings
            .range(bounds)
            .map(|(key, root)| (key, root.blocks()))
    }

    pub fn docs(&self) -> impl Iterator<Item = (&R, &RowDocMeta)> {
        self.docs.iter()
    }

    /// Incremental row delta over canonical term sets. An unchanged term
    /// replaces its posting along one path, including any changed length.
    pub fn apply_row_delta(
        &mut self,
        row_id: R,
        before_raw: Option<&[(K, u64)]>,
        after_raw: Option<(&[(K, u64)], u64)>,
    ) {
        let mut before = canonicalize_emit(before_raw.unwrap_or_default().iter().cloned())
            .into_iter()
            .peekable();
        let (after_raw, new_len) =
            after_raw.map_or((&[][..], None), |(terms, len)| (terms, Some(len)));
        let previous_len = self.doc_len(row_id);
        for (key, tf) in canonicalize_emit(after_raw.iter().cloned()) {
            while before.peek().is_some_and(|(old_key, _)| old_key < &key) {
                let (removed, _) = before.next().expect("peeked term");
                self.remove_posting(&removed, row_id);
            }
            let previous = before.next_if(|(old_key, _)| old_key == &key);
            let doc_len = new_len.expect("emitted terms have a document length");
            if previous.is_some_and(|(_, old_tf)| old_tf == tf) && previous_len == Some(doc_len) {
                continue;
            }
            self.insert_posting(
                key,
                PostingEntry {
                    row_id,
                    tf,
                    doc_len,
                },
            );
        }
        for (key, _) in before {
            self.remove_posting(&key, row_id);
        }
        self.replace_doc_length(row_id, new_len);
    }

    fn doc_len(&self, row_id: R) -> Option<u64> {
        self.doc_meta(row_id).map(|meta| meta.doc_len)
    }

    fn replace_doc_length(&mut self, row_id: R, next: Option<u64>) {
        if self.doc_len(row_id) == next {
            return;
        }
        let previous = if let Some(doc_len) = next {
            self.total_doc_len += u128::from(doc_len);
            self.docs.insert(row_id, RowDocMeta { doc_len })
        } else {
            self.docs.remove(&row_id)
        };
        if let Some(previous) = previous {
            self.total_doc_len -= u128::from(previous.doc_len);
        }
    }

    /// Deterministic full rebuild from an iterator of `(row_id, raw_postings, doc_len)`.
    pub fn rebuild<'a>(rows: impl IntoIterator<Item = (R, &'a [(K, u64)], u64)>) -> Self
    where
        K: Clone + 'a,
    {
        let mut index = Self::new();
        for (row_id, raw, doc_len) in rows {
            index.apply_row_delta(row_id, None, Some((raw, doc_len)));
        }
        index
    }

    fn insert_posting(&mut self, key: K, entry: PostingEntry<R>) {
        let next = match self.postings.get(&key) {
            Some(tree) => tree.insert(entry),
            None => PostingTree::leaf(PostingBlock::from_entries(vec![entry])),
        };
        self.postings.insert(key, next);
    }

    fn remove_posting(&mut self, key: &K, row_id: R) {
        let Some(tree) = self.postings.get(key) else {
            return;
        };
        match tree.remove(row_id) {
            Some(next) => {
                self.postings.insert(key.clone(), next);
            }
            None => {
                self.postings.remove(key);
            }
        }
    }
}

impl<K: Ord + Clone, R: Copy + Ord> PartialEq for MultikeyPostingIndex<K, R> {
    fn eq(&self, other: &Self) -> bool {
        self.docs == other.docs
            && self.key_count() == other.key_count()
            && self.postings.iter().zip(other.postings.iter()).all(
                |((key, root), (other_key, other_root))| {
                    key == other_key
                        && root
                            .blocks()
                            .flat_map(|block| &block.entries)
                            .eq(other_root.blocks().flat_map(|block| &block.entries))
                },
            )
    }
}

impl<K: Ord + Clone, R: Copy + Ord> Eq for MultikeyPostingIndex<K, R> {}
