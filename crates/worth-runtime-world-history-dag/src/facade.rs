//! Parent selection, generation arithmetic, and bounded retained-history walks.

pub use crate::dag::{
    admit_merge, exclusive_commits, joined_jump, maximal_common_ancestors, select_parent,
    successor_generation, CommitParentEdge, ExclusiveCommits, FirstParentFastForward,
    FirstParentRelation, MergeBases, MergeClaim, MergeParentsDenial, ParentSelectionDenial,
    RetainedCommit, RetainedHistory, WalkDenial, FRONTIER_ENTRY_BYTES,
};
