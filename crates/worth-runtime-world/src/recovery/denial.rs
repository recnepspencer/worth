/// Truthful denial from the owning recovery catalog or its lifecycle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuntimeWorldRecoveryDenial {
    HomeProgramTransitionRequired,
    RecoveredCustodyRequired,
    ContinuationAlreadyCommitted,
    ContinuationAlreadyStarted,
    ReleaseAlreadyStarted,
    ReopenRequired,
    OwnerUnavailable(crate::lifecycle::RuntimeWorldOwnerUnavailable),
    ForeignHandle,
    StaleIncarnation,
    MissingRecord,
    Busy,
    TooYoung,
    ClockRegressed,
    CallerCapabilityLive,
    SettlementRequired,
    SettlementEvidenceUnavailable,
    OriginalSourceUnavailable,
    OriginalSourceMismatch,
    OutputCapacityExhausted,
    /// The installed cross-branch admission refused the recovered fork; the
    /// original stays retained.
    CrossBranchRefused,
}
impl From<crate::lifecycle::RuntimeWorldOwnerUnavailable> for RuntimeWorldRecoveryDenial {
    fn from(value: crate::lifecycle::RuntimeWorldOwnerUnavailable) -> Self {
        Self::OwnerUnavailable(value)
    }
}

use worth_execution::report::Disposition::*;
use worth_execution::report::RetryHint::{AfterBackoff, WithFreshAuthority};

crate::denial_report::world_denial_report!(RuntimeWorldRecoveryDenial, "recovery", {
    Self::HomeProgramTransitionRequired => (
        "home_program_transition_required",
        "Recovery requires an admitted Home program transition.",
        (Authorization, Reauthorize)
    ),
    Self::RecoveredCustodyRequired => (
        "recovered_custody_required",
        "Recovery requires the original recovered custody.",
        (Authorization, Reauthorize)
    ),
    Self::ContinuationAlreadyCommitted => (
        "continuation_already_committed",
        "The recovery continuation is already committed.",
        (Conflict, Final)
    ),
    Self::ContinuationAlreadyStarted => (
        "continuation_already_started",
        "The recovery continuation is already in progress.",
        (Conflict, Final)
    ),
    Self::ReleaseAlreadyStarted => (
        "release_already_started",
        "The recovery release is already in progress.",
        (Conflict, Final)
    ),
    Self::ReopenRequired => (
        "reopen_required",
        "Reopen the Home before continuing recovery.",
        (Unavailable, Retry(WithFreshAuthority))
    ),
    Self::OwnerUnavailable(cause) => (
        "owner_unavailable",
        "The World owner is unavailable.",
        (Unavailable, Retry(WithFreshAuthority)); cause
    ),
    Self::ForeignHandle => (
        "foreign_handle",
        "The recovery handle belongs to another owner.",
        (Authorization, Reauthorize)
    ),
    Self::StaleIncarnation => (
        "stale_incarnation",
        "The recovery handle belongs to a stale incarnation.",
        (Conflict, Retry(WithFreshAuthority))
    ),
    Self::MissingRecord => ("missing_record", "The recovery record is unavailable.", (NotFound, Final)),
    Self::Busy => ("busy", "The recovery catalog is busy.", (Unavailable, Retry(AfterBackoff))),
    Self::TooYoung => (
        "too_young",
        "The minimum recovery cleanup age has not elapsed.",
        (Conflict, Retry(AfterBackoff))
    ),
    Self::ClockRegressed => (
        "clock_regressed",
        "The World clock cannot establish the recovery record's age.",
        (Indeterminate, Escalate)
    ),
    Self::CallerCapabilityLive => (
        "caller_capability_live",
        "A caller still holds the recovery capability.",
        (Conflict, Final)
    ),
    Self::SettlementRequired => (
        "settlement_required",
        "The recovery record requires settlement.",
        (Conflict, Final)
    ),
    Self::SettlementEvidenceUnavailable => (
        "settlement_evidence_unavailable",
        "Evidence for recovery settlement is unavailable.",
        (Unavailable, Final)
    ),
    Self::OriginalSourceUnavailable => (
        "original_source_unavailable",
        "The original recovery source is unavailable.",
        (Unavailable, Final)
    ),
    Self::OriginalSourceMismatch => (
        "original_source_mismatch",
        "The recovery source does not match the original.",
        (RelationLaw, Escalate)
    ),
    Self::OutputCapacityExhausted => (
        "output_capacity_exhausted",
        "The World recovery output capacity is exhausted.",
        (Exhausted, Final)
    ),
    Self::CrossBranchRefused => (
        "cross_branch_refused",
        "The installed cross-branch admission refused the recovered fork.",
        (Invariant, Final)
    ),
});

/// Refusal from the request or the original World recovery owner.
#[derive(Debug)]
pub enum RuntimeWorldRecoveryRequestDenial {
    Request(worth_execution::WorkCeilingDenial),
    Recovery(RuntimeWorldRecoveryDenial),
}

crate::denial_report::world_denial_report!(RuntimeWorldRecoveryRequestDenial, "recovery_request", {
    Self::Request(cause) => (
        "stopped",
        "The original execution request stopped World recovery.",
        (from cause)
    ),
    Self::Recovery(cause) => (
        "owner",
        "World refused recovery of the original effects.",
        (from cause)
    ),
});
