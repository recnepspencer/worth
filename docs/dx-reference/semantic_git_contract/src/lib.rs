//! Target signatures for Semantic Git.
//!
//! `docs/dx-reference/semantic_git_agent.rs` compiles against this crate until
//! the Query host ships every capability it uses. `Home` and `Session` stand for
//! the shipped host types of those names. `worth_query_host::facade::forks`
//! ships the forks and dry runs; review, merge and promotion do not exist yet.
//!
//! Nothing here runs. Every handle a Home would issue is uninhabited, so a
//! signature is a complete claim and no method body can be reached. Only the
//! values a caller authors (names, specifications, keys) can be constructed.
#![forbid(unsafe_code)]

mod branches;
mod conflict;
mod denial;
mod fork;
mod home;
mod merge_session;
mod names;
mod promotion;
mod review;
mod typestate_fences;

pub use branches::{
    BranchProtection, BranchSession, CherryPickOptions, CherryPickParent, CommitSettlement, Diff,
    DiffPage, HomeBranches, MergeOptions, MergePreview, ProductBranch, ProductHead, RevertOptions,
    SessionBranches,
};
pub use conflict::{
    CapabilityConflict, EndpointConflict, EndpointResolution, FieldConflict, FieldResolution,
    InvariantConflict, InvariantResolution, LifecycleConflict, LifecycleResolution, NamingConflict,
    NamingResolution, NamingResolutionPosture, SetConflict, SetResolution, UnresolvedConflict,
};
pub use denial::{MergeDenial, NameDenial};
pub use fork::{
    BranchLease, DryRunOnly, DryRunOutcome, Fork, ForkOrigin, ForkPrincipalPolicy, ForkSession,
    ForkSpec, Live, LiveForkPrincipalPolicy, MigrationDryRunReport, OutboundPosture, Promotable,
    Sandboxed,
};
pub use home::{
    AuthContext, CorrectiveEdit, Edit, Home, InstallableProgram, MigrationPlan, Principal,
    RequestScope, Session,
};
pub use merge_session::{MergeProposal, MergeSession, Open, ProposeOutcome, Resolved};
pub use names::{
    BranchName, HistoryRefValue, IdempotencyKey, MergeSessionId, MigrationPlanDigest, ProductName,
    ProductRevision, ProposalId, ReviewDigest, TagName,
};
pub use promotion::{PromotionFate, PromotionKey, PromotionSettlement};
pub use review::{ApproveMerge, MergeAbility, ReviewPacket};

/// The reference workflow, compiled wherever this crate's doctests run.
#[doc = concat!("```no_run\n", include_str!("../../semantic_git_agent.rs"), "\n```")]
mod reference_workflow {}
