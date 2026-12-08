#![allow(
    clippy::needless_match,
    clippy::ptr_arg,
    clippy::question_mark,
    reason = "the verifier specifies these bodies over Vec and explicit matches"
)]
//! The shape of World history: parents, generations, and the walks over them.
//!
//! Plain `cargo` compiles these exact bodies without `vstd`, and
//! `tools/verus/run_verus.py check` proves them. A commit is named by its owner
//! ordinal. Its generation is 0 for a root and one more than its newest parent
//! otherwise, so every walk visits a commit only after everything above it.

mod exclusive;
mod first_parent;
mod frontier;
pub use frontier::FRONTIER_ENTRY_BYTES;
mod lca_walker;
mod mainline_jump;
mod merge_parents;
mod parent_edge;
#[cfg(verus_keep_ghost)]
mod relation;
#[cfg(verus_keep_ghost)]
mod walk_lemmas;
#[cfg(verus_keep_ghost)]
mod walk_settlement;

pub use exclusive::{exclusive_commits, ExclusiveCommits};
pub use first_parent::{FirstParentFastForward, FirstParentRelation};
pub use lca_walker::{maximal_common_ancestors, MergeBases};
pub use mainline_jump::joined_jump;
pub use merge_parents::{admit_merge, successor_generation, MergeClaim, MergeOrdinals};
pub use parent_edge::{select_parent, CommitParentEdge};

#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus_items! {
    /// One retained commit as a walk reads it.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    // v2-guard: plain-data
    pub struct RetainedCommit {
        pub generation: u64,
        /// The first parent, `parent[0]`. A root has none.
        pub mainline: Option<u64>,
        /// The merged parent, `parent[1]`. Only a merge has one.
        pub source: Option<u64>,
    }

}

/// The history a walk reads. The owner answers for every commit it retains.
// v2-guard: law-trait
#[cfg(not(verus_keep_ghost))]
pub trait RetainedHistory {
    fn read(&self, commit: u64) -> Option<RetainedCommit>;
}

#[cfg(verus_keep_ghost)]
verus! {
    /// The history a walk reads. `generation`, `mainline` and `source` describe
    /// every commit that ever existed; `read` answers only for retained ones.
    // v2-guard: law-trait
    pub trait RetainedHistory {
        spec fn retained(&self, commit: u64) -> bool;
        spec fn generation(&self, commit: u64) -> u64;
        spec fn mainline(&self, commit: u64) -> Option<u64>;
        spec fn source(&self, commit: u64) -> Option<u64>;

        fn read(&self, commit: u64) -> (found: Option<RetainedCommit>)
            ensures
                found is Some <==> self.retained(commit),
                found matches Some(read) ==> read.generation == self.generation(commit)
                    && read.mainline == self.mainline(commit)
                    && read.source == self.source(commit);
    }
}
