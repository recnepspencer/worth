#![forbid(unsafe_code)]
//! Revision and admission contracts for application-wide relational data.

mod admission;
mod branch_key_membership;
mod contribution_branches;
mod contribution_index;
mod head_moves;
mod reachability;
mod revision;

pub use admission::{SubstrateDenial, SubstrateWritePosture};
pub use branch_key_membership::{BranchKeyMembership, EntityContributionChange, MembershipPlan};
pub use contribution_branches::{BranchSelection, SelectionPlan};
pub use contribution_index::BranchContributionIndex;
pub use head_moves::{CrossBranchHeads, HeadMove, HeadMoveDenial, HeadMovePlan};
pub use reachability::{
    CrossBranchReachability, PreparedReachability, ReachabilityChange, ReachabilityDenial,
};
pub use revision::{ExpectedSubstrateRev, SubstrateReadLoan, SubstrateSeq};
