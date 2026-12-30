//! The persistent tree and the indexes built on it, through the public API.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::as_conversions,
    reason = "tests fail loudly on unexpected values, index fixtures they built and cast small test counts"
)]
mod suite {
    mod adversarial_shapes;
    mod cold_reads;
    mod edit_batch;
    mod flush;
    mod folded;
    mod intervals;
    mod load_faults;
    mod node_decode;
    mod oracle;
    pub mod page_codec;
    mod paged_indexes;
    mod paged_oracle;
    pub mod paged_store;
    mod postings;
    mod regions;
    mod retained_roots;
    mod spatial;
    mod tree_diff;
    pub mod tree_shape;
}

use std::fmt::Debug;

pub use suite::{page_codec, paged_store, tree_shape};
use worth_id::{CommitSeq, RecoveryEpoch, Stamp};
use worth_ptree::{CountAndMaxStamp, PTree, Summary};

use crate::page_codec::Codec;
use crate::paged_store::PageStore;

pub fn stamp(seq: u64) -> Stamp {
    Stamp::new(RecoveryEpoch::FIRST, CommitSeq::new(seq))
}

/// Rows over a paged store.
pub type Paged<K, V, S> = PTree<K, V, S, PageStore<K, V, S>>;
pub type PagedRows = Paged<u64, Stamp, CountAndMaxStamp>;

/// `tree` flushed and reopened from its root handle alone, as a manifest
/// would reopen it.
pub fn reopened<K, V, S>(tree: &Paged<K, V, S>) -> Paged<K, V, S>
where
    K: Codec + Ord + Clone + Debug,
    V: Codec + Clone,
    S: Codec + Summary<K, V>,
{
    let flushed = tree.flush().expect("flush");
    match flushed.root_handle() {
        Some(root) => PTree::from_cold_root(
            tree.store().clone(),
            *root,
            flushed.len(),
            flushed.summary(),
        ),
        None => PTree::new(tree.store().clone()),
    }
}

/// A small deterministic generator, so sized tests need no seed plumbing.
pub struct Seed(pub u64);

impl Seed {
    pub fn below(&mut self, limit: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % limit
    }
}
