//! Multi-key (posting-list) managed index substrate, quantized integer BM25
//! top-k branch-and-bound ranking, and persisted sealed index pages (Issue #610).
//!
//! Formally verified in `specs/quint/managed_multikey_index/` and
//! `proofs/lean/managed_multikey_index/`.

pub mod bm25_topk;
pub mod canonical_emit;
pub mod persisted_pages;
pub mod posting_index;
mod posting_tree;
pub mod probes;

#[cfg(test)]
mod allocation_tests;
#[cfg(test)]
mod itf_trace_tests;
#[cfg(test)]
mod search_oracle;
#[cfg(test)]
mod temporal_tests;
#[cfg(test)]
mod tests;

pub use bm25_topk::{
    block_bm25_upper_bound, bm25_row_score, bm25_term_score, idf_quant, tf_norm_quant, top_k_bm25,
    Bm25BlockSummary, Bm25CorpusStats, ScoredRow, TopKResult,
};
pub use canonical_emit::canonicalize_emit;
pub use persisted_pages::{
    reopen_persisted_pages, seal_persisted_pages, AuthorityReopenContext,
    PersistedIndexReopenOutcome, PersistedMultikeyIndexManifest, PersistedMultikeyIndexRoot, PersistedMultikeyIndexStamp,
    PersistedPostingPageHeader, WalRowDelta,
};
pub use posting_index::{
    MultikeyPostingIndex, PostingBlock, PostingEntry, RowDocMeta, POSTING_BLOCK_SIZE,
};
pub use probes::{probe_and, probe_exact, probe_or, probe_range};
