//! Semantic git: branch references and their transition table, the
//! content-addressed commit graph, and the structural three-way merge.

mod branch_ref;
pub use branch_ref::Execution;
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
mod reach;
mod splits;
mod transition;

pub use branch_ref::{
    BranchRef, DurabilityPolicy, ExpectedHeadToken, HeadWire, Sharing, HEAD_WIRE_BYTES,
};
pub(crate) use commit_meta::Attribution;
pub use commit_meta::{CommitMeta, MAX_COMMIT_SUMMARY};
pub use counter::SharedCounters;
pub(crate) use counter::Transfer;
pub use decision::MergeDecision;
pub use history::CommitKind;
pub use history::{commit_id, CommitGraph, CommitNode, RelationalLimits, Snapshot};
pub(crate) use history::{kind_of, kind_tag};
pub use holders::{reconcile_holders, restore_name, settle_dead_name};
pub(crate) use laws::{kept, law_of};
pub(crate) use manual::ManualMerge;
pub use merge::{merge_rows, MergeOutcome, MergeSides};
pub use merge::{ConflictKind, DerivedChoice, MergeConflict, Resolutions, Side};
pub use placement::only_holder_scopes;
pub use transition::{transition, Movement};
