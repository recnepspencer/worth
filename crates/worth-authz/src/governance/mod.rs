//! Branch governance: one authorization policy, branch protection, and the
//! merge gate.

mod branch;
mod duty;
mod lifecycle;
mod merge;
mod protection;

pub use branch::{BranchAuthorization, WriteAdmission, WriteRequest};
pub use duty::require_distinct_recorded_actor;
pub use lifecycle::BranchAdmission;
pub use merge::{MergeAdmission, MergeRequest, RebacMergeGate};
pub use protection::{BranchOperation, BranchProtection};
