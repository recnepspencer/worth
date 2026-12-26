//! Branch governance: one authorization policy, branch protection, and the
//! merge gate.

mod allocation;
mod branch;
mod clauses;
mod duty;
mod lifecycle;
mod merge;
mod policy;
mod protection;
mod publication;
mod quorum;
mod subject;

pub use branch::{BranchAuthorization, ScopeWriteProbe, WriteAdmission, WriteRequest};
pub use clauses::{ApprovalClause, QuorumExpr};
pub use duty::require_distinct_recorded_actor;
pub use lifecycle::BranchAdmission;
pub use merge::{MergeAdmission, MergeRequest, RebacMergeGate};
pub use policy::{BranchPolicyId, Bypass, GateId, RuleId};
pub use protection::{BranchOperation, BranchProtection, ProtectionRule};
pub use publication::{
    BranchIntent, ExtraClauses, PublicationEdit, PublicationEdits, RefOrigin, SignedAction,
};
pub use quorum::{ApprovalDiscard, AuthorSet, QuorumProgress};
pub use subject::{ActionApprovalRequest, ApprovalFreshness, ApprovalSubject, QuorumRequest};
