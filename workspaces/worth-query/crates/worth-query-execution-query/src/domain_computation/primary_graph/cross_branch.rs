//! Cross-branch projections and their invariants, installed on one Home.
//!
//! The projection judges every head move the Home's World admits. A commit
//! is judged once at Relational's commit boundary, from the rows it changes;
//! its publication is judged again against the settled state, so two
//! concurrent commits cannot both pass on a stale reading.
mod commit_rule;
mod engine;
mod entry;
mod global_reads;
mod rebuild;

pub use commit_rule::CrossBranchCommitRule;
pub use engine::{
    CrossBranchGlobalPort, CrossBranchInvariants, GlobalJudge, WorthQueryCrossBranchProjection,
};
pub use global_reads::{GlobalCrossBranchReads, GlobalField, NoGlobalRecords};
pub use rebuild::{rebuild_heads, rebuild_selection, verify_journal};
