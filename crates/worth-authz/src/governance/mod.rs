//! Branch governance: one authorization policy, branch protection, and the
//! merge gate.

mod branch;
mod merge;
mod protection;

pub use branch::{BranchAuthorization, WriteAdmission, WriteRequest};
pub use merge::{MergeAdmission, MergeRequest, RebacMergeGate};
pub use protection::BranchProtection;
