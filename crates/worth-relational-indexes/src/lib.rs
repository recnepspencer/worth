//! Relational derived index planning and maintenance.
#![forbid(unsafe_code)]
#![deny(unreachable_patterns)]
#![cfg_attr(test, allow(clippy::disallowed_methods))]

#[doc(hidden)]
#[path = "internal_port.rs"]
pub mod internal_port;

use internal_port::*;

use worth_relational_branch::internal_port as branch;
use worth_relational_contracts::internal_port as contracts;

mod augmented_tree;
mod avl_balance;

pub use augmented_tree::{
    augment_insert, augment_remove, fold_copy_summaries, AugmentedIndexDenial, AugmentedNode,
    AugmentedTreeEdit, AugmentedTreeFault, RelationalAugmentedIndex,
    RelationalAugmentedIndexDomain,
};

mod inverse_predicate_tree;
pub use inverse_predicate_tree::{
    InversePredicateTree, InversePredicateTreeDenial, PredicateSummary, RetiredPredicate,
};

mod occurrence_postings;
pub use occurrence_postings::{OccurrenceCompletenessDenial, OccurrencePostings};

mod checked_summary_tree;
pub use checked_summary_tree::{verify_checked_summaries, CheckedSummarySourceTree};

mod stock_domains;
pub use stock_domains::{
    compare_text_metered, decode_f64_box, encode_f64_box, prefix_bounds_may_match_metered,
    prefix_order_metered, prefix_watch_bounds_may_match_metered, AxisBounds, AxisBoxDomain,
    AxisBoxKey, AxisEnvelope, Interval1DDomain, OrderedCoordinate, PrefixOrder, RangeInclusion,
    SpatialBox3D, StockIndexDenial, TextPrefixDomain, TextPrefixKey,
};

mod node_pages;
pub use node_pages::{
    NodePageControl, NodePageDenial, NodePages, NodeRead, PageEdit, PageInspection,
    PageSealObservation, PAGE_SIZE,
};

pub mod multikey_postings;
pub use multikey_postings::{
    block_bm25_upper_bound, bm25_row_score, bm25_term_score, canonicalize_emit, idf_quant,
    probe_and, probe_exact, probe_or, probe_range, reopen_persisted_pages, seal_persisted_pages,
    tf_norm_quant, top_k_bm25, AuthorityReopenContext, Bm25BlockSummary, Bm25CorpusStats,
    MultikeyPostingIndex, PersistedIndexReopenOutcome, PersistedMultikeyIndexManifest, PersistedMultikeyIndexRoot,
    PersistedMultikeyIndexStamp, PersistedPostingPageHeader, PostingBlock, PostingEntry, RowDocMeta,
    ScoredRow, TopKResult, WalRowDelta, POSTING_BLOCK_SIZE,
};
