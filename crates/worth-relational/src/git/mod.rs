//! Semantic git: branch references and their transition table, the
//! content-addressed commit graph, and the structural three-way merge.

mod branch_ref;
pub(crate) use branch_ref::Execution;
mod commit_meta;
mod commit_page;
mod conflict;
mod counter;
mod decision;
mod history;
mod holders;
mod laws;
mod manual;
mod merge;
mod placement;
mod rollback;
mod splits;
mod transition;
pub(crate) use rollback::{Rollback, RollbackState};

pub use branch_ref::{BranchRef, DurabilityPolicy, ExpectedHeadToken, Sharing};
pub(crate) use commit_meta::Attribution;
pub use commit_meta::{CommitMeta, MAX_COMMIT_SUMMARY};
pub(crate) use counter::{SharedCounters, Transfer};
pub use decision::MergeDecision;
pub use history::CommitKind;
pub(crate) use history::{commit_id, kind_of, kind_tag, CommitGraph, CommitNode, Snapshot};
pub(crate) use holders::{reconcile_holders, settle_dead_name};
pub(crate) use laws::unchanged;
pub(crate) use manual::ManualMerge;
pub(crate) use merge::{authored, merge_rows, MergeOutcome, MergeSides};
pub use merge::{ConflictKind, MergeConflict, Resolutions, Side};
pub(crate) use placement::only_holder_scopes;
pub use transition::{transition, Movement};
