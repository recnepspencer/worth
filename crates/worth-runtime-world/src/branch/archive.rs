//! Denials from the World branch closure boundary.
use crate::durability::WorldDurableMediumDenial;
use worth_execution::report::Disposition::{Escalate, Final, Retry};
use worth_execution::report::RetryHint::{AfterBackoff, WithFreshAuthority};
use worth_execution::{ExecutionStop, WorkCeilingDenial};

#[derive(Debug)]
pub enum RuntimeWorldBranchArchiveDenial {
    OwnerUnavailable,
    BranchUnavailable,
    PrimaryBranch,
    ActiveBranch,
    AlreadyArchived,
    Busy,
    RecoveryPending,
    Request(WorkCeilingDenial),
    Durable(WorldDurableMediumDenial),
    Protection(super::BranchProtectionDenial),
    Observation(super::RuntimeWorldBranchAdmissionDenial),
    PendingRequest(ExecutionStop),
    ReopenRequired,
}

crate::denial_report::world_denial_report!(RuntimeWorldBranchArchiveDenial, "branch_archive", {
    Self::OwnerUnavailable => ("owner_unavailable", "The World owner is unavailable.", (Unavailable, Retry(WithFreshAuthority))),
    Self::BranchUnavailable => ("branch_unavailable", "The branch occurrence is unavailable.", (NotFound, Final)),
    Self::PrimaryBranch => ("primary_branch", "The primary World branch cannot be archived.", (Conflict, Final)),
    Self::ActiveBranch => ("active_branch", "The active World branch cannot be archived.", (Conflict, Final)),
    Self::AlreadyArchived => ("already_archived", "The branch is already archived.", (Conflict, Final)),
    Self::Busy => ("busy", "The World cannot close the branch while an operation is pending.", (Conflict, Retry(AfterBackoff))),
    Self::RecoveryPending => ("recovery_pending", "Settle retained World recovery records before archiving a branch.", (Conflict, Escalate)),
    Self::Request(cause) => ("request", "Execution stopped World branch archival.", (from cause)),
    Self::Durable(cause) => ("durable", "The durable World refused branch archival.", (from cause)),
    Self::Protection(cause) => ("protection", "The branch's protection forbids archiving it.", (from cause)),
    Self::Observation(cause) => ("observation", "The protected archive could not be observed.", (from cause)),
    Self::PendingRequest(cause) => ("pending_request", "Reopen to settle the accepted branch archive.", (Indeterminate, Escalate); cause),
    Self::ReopenRequired => ("reopen_required", "Reopen to settle the branch archive.", (Indeterminate, Escalate)),
});
