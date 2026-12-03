//! Block-partitioned ordered `(Key, RowId)` posting-list index with incremental
//! delta maintenance (`proofs/lean/managed_multikey_index/ManagedMultikeyIndex/PostingList.lean`
//! and `PostingDelta.lean`).
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

use super::bm25_topk::{Bm25BlockSummary, Bm25CorpusStats};
use super::canonical_emit::canonicalize_emit;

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

    pub fn recompute_summary(&mut self) {
        self.summary = summarize_entries(&self.entries);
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

/// Ordered multi-key (1->N) posting-list index partitioned into bounded blocks.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct MultikeyPostingIndex<K: Ord, R: Copy + Ord> {
    pub(crate) postings: BTreeMap<K, Vec<PostingBlock<R>>>,
    pub(crate) docs: BTreeMap<R, RowDocMeta>,
    pub(crate) total_doc_len: u128,
}

impl<K: Ord, R: Copy + Ord> Default for MultikeyPostingIndex<K, R> {
    fn default() -> Self {
        Self::new()
    }
}

impl<K: Ord, R: Copy + Ord> MultikeyPostingIndex<K, R> {
    pub fn new() -> Self {
        Self {
            postings: BTreeMap::new(),
            docs: BTreeMap::new(),
            total_doc_len: 0,
        }
    }

    /// Number of indexed source rows.
    pub fn doc_count(&self) -> usize {
        self.docs.len()
    }

    /// Number of distinct posting keys currently indexed.
    pub fn key_count(&self) -> usize {
        self.postings.len()
    }

    /// Document metadata for one indexed row, if present.
    pub fn doc_meta(&self, row_id: R) -> Option<RowDocMeta> {
        self.docs.get(&row_id).copied()
    }

    /// Unfiltered corpus stats across all indexed rows.
    /// Note: top-k BM25 folds stats over *authorized* rows only via `top_k_bm25`.
    pub fn raw_corpus_stats(&self) -> Bm25CorpusStats {
        let total = self.docs.len() as u64;
        if total == 0 {
            return Bm25CorpusStats::default();
        }
        Bm25CorpusStats {
            total_docs: total,
            avg_doc_len: (self.total_doc_len / u128::from(total)) as u64,
        }
    }

    /// Posting blocks for `key`, if any live rows emit `key`.
    pub fn blocks_for_key(&self, key: &K) -> &[PostingBlock<R>] {
        self.postings.get(key).map_or(&[], Vec::as_slice)
    }

    /// All key -> blocks entries (ordered ascending by `K`).
    pub fn key_blocks(&self) -> &BTreeMap<K, Vec<PostingBlock<R>>> {
        &self.postings
    }

    /// Document table (ordered ascending by `R`).
    pub fn docs(&self) -> &BTreeMap<R, RowDocMeta> {
        &self.docs
    }

    /// Incremental row delta maintenance (`PostingDelta.lean: applyDelta_equiv_rebuild`):
    /// retracts all canonical keys emitted by `before_raw` (if any) and inserts
    /// all canonical keys emitted by `after_raw` (if any).
    pub fn apply_row_delta(
        &mut self,
        row_id: R,
        before_raw: Option<&[(K, u64)]>,
        after_raw: Option<(&[(K, u64)], u64)>,
    ) where
        K: Clone,
    {
        if let Some(before) = before_raw {
            let old_keys = canonicalize_emit(before.iter().cloned());
            for (key, _) in old_keys {
                self.remove_posting(&key, row_id);
            }
            if let Some(prev) = self.docs.remove(&row_id) {
                self.total_doc_len = self.total_doc_len.saturating_sub(u128::from(prev.doc_len));
            }
        }
        if let Some((after, doc_len)) = after_raw {
            let new_keys = canonicalize_emit(after.iter().cloned());
            for (key, tf) in new_keys {
                self.insert_posting(
                    key,
                    PostingEntry {
                        row_id,
                        tf,
                        doc_len,
                    },
                );
            }
            if let Some(prev) = self.docs.insert(row_id, RowDocMeta { doc_len }) {
                self.total_doc_len = self.total_doc_len.saturating_sub(u128::from(prev.doc_len));
            }
            self.total_doc_len = self.total_doc_len.saturating_add(u128::from(doc_len));
        }
    }

    /// Deterministic full rebuild from an iterator of `(row_id, raw_postings, doc_len)`.
    pub fn rebuild<'a>(
        rows: impl IntoIterator<Item = (R, &'a [(K, u64)], u64)>,
    ) -> Self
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
        let blocks = self.postings.entry(key).or_default();
        if blocks.is_empty() {
            blocks.push(PostingBlock::from_entries(vec![entry]));
            return;
        }
        let block_idx = blocks
            .iter()
            .position(|b| b.entries.last().is_some_and(|last| entry.row_id <= last.row_id))
            .unwrap_or(blocks.len() - 1);
        let block = &mut blocks[block_idx];
        match block.entries.binary_search_by_key(&entry.row_id, |e| e.row_id) {
            Ok(pos) => block.entries[pos] = entry,
            Err(pos) => block.entries.insert(pos, entry),
        }
        if block.entries.len() > POSTING_BLOCK_SIZE {
            let mid = block.entries.len() / 2;
            let right_entries = block.entries.split_off(mid);
            block.recompute_summary();
            let right_block = PostingBlock::from_entries(right_entries);
            blocks.insert(block_idx + 1, right_block);
        } else {
            block.recompute_summary();
        }
    }

    fn remove_posting(&mut self, key: &K, row_id: R) {
        let Some(blocks) = self.postings.get_mut(key) else {
            return;
        };
        let Some(block_idx) = blocks
            .iter()
            .position(|b| b.entries.last().is_some_and(|last| row_id <= last.row_id))
        else {
            return;
        };
        let block = &mut blocks[block_idx];
        if let Ok(pos) = block.entries.binary_search_by_key(&row_id, |e| e.row_id) {
            block.entries.remove(pos);
            if block.entries.is_empty() {
                blocks.remove(block_idx);
            } else {
                block.recompute_summary();
            }
        }
        if blocks.is_empty() {
            self.postings.remove(key);
        }
    }
}
