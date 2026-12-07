//! Cross-branch projections and their invariants, installed on one Home.
//!
//! The projection judges every head move the Home's World admits. A commit
//! is judged once at Relational's commit boundary, from the rows it changes;
//! its publication is judged again against the settled state, so two
//! concurrent commits cannot both pass on a stale reading.
mod commit_rule;
mod declared;
mod engine;
mod entry;
mod global_reads;
mod head_rows;
mod pending_install;
mod reads;
mod rebuild;
mod reduction;
mod validated;

pub use commit_rule::CrossBranchCommitRule;
pub use declared::CrossBranchInvariants;
pub use engine::{CrossBranchGlobalPort, WorthQueryCrossBranchProjection};
pub use pending_install::PendingCrossBranchInstall;
pub use global_reads::{GlobalCrossBranchReads, GlobalField, NoGlobalRecords};
pub use head_rows::{map_head, ProjectedFields, ProjectedHeadLoader};
pub use reads::{
    CrossBranchCustody, CrossBranchCustodyDenial, CrossBranchCustodyPin, CrossBranchKeyResult,
    CrossBranchProjectionReads,
};
pub use rebuild::{rebuild_heads, verify_journal, CrossBranchJournalCheck};
