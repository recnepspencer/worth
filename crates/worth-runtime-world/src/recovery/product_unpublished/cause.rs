/// Why at least one owner effect survived without a product-reference move.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProductUnpublishedCause {
    /// World accepted the original durable open before Native preparation.
    OpenAttemptRetained,
    RecoveredWithoutProductMovement,
    WorldOccurrencePending,
    OriginalObservationStopped(
        worth_relational::facade::transactions::RelationalExecutionDenialCause,
    ),
    OriginalObservationUnavailable,
    WorldOccurrenceRefused,
    WorldOccurrenceReadmissionRequired,
    SiblingOwnerDenied,
    CallerAbandoned,
    SettlementPending,
    CancellationAfterEffect,
    DeadlineAfterEffect,
    StaleProductHead,
    OwnerLost,
    CorrespondenceRebindRequired,
    /// A performed fork could not admit its destination observation or protection.
    DestinationAdmissionDenied,
    RetentionAdmissionDenied,
    ProductPublicationLost,
    /// The branch's protection changed after the owners acted and before the
    /// reference would have moved.
    BranchProtectionRefused,
    /// The Relational owner could not establish whether its commit became
    /// durable. It refuses every later publication until it is reopened, and
    /// reopening is what resolves the commit's fate.
    RelationalDurabilityUnresolved,
}

impl ProductUnpublishedCause {
    /// Capacity, affinity, and arithmetic failures do not establish owner loss.
    pub(crate) fn from_retention_denial(
        denial: &crate::retention::RetentionObligationDenial,
    ) -> Self {
        use crate::retention::RetentionObligationDenial;
        use worth_relational::facade::branch::RelationalBranchBasisDenial;
        use worth_signal::facade::branch::SignalBranchRetentionAcquisitionDenial;
        match denial {
            RetentionObligationDenial::Relational(
                RelationalBranchBasisDenial::OwnerUnavailable,
            )
            | RetentionObligationDenial::Signal(
                SignalBranchRetentionAcquisitionDenial::OwnerUnavailable(_),
            ) => Self::OwnerLost,
            _ => Self::RetentionAdmissionDenied,
        }
    }
}

use worth_execution::report::Disposition::{Escalate, Final, Reauthorize, Retry};
use worth_execution::report::RetryHint::{AfterBackoff, AfterBasisAdvance, WithFreshAuthority};

crate::denial_report::world_denial_report!(ProductUnpublishedCause, "product_unpublished", {
    Self::OpenAttemptRetained => (
        "open_attempt_retained",
        "The accepted World open was retained for recovery.",
        (Indeterminate, Escalate)
    ),
    Self::RecoveredWithoutProductMovement => (
        "recovered_without_product_movement",
        "Recovered owner effects remain unpublished.",
        (Indeterminate, Escalate)
    ),
    Self::WorldOccurrencePending => (
        "world_occurrence_pending",
        "The World occurrence is still pending.",
        (Conflict, Retry(AfterBackoff))
    ),
    Self::OriginalObservationStopped(cause) => (
        "original_observation_stopped",
        "The original Relational observation stopped.",
        (from cause)
    ),
    Self::OriginalObservationUnavailable => (
        "original_observation_unavailable",
        "The original publication observation is unavailable.",
        (Unavailable, Final)
    ),
    Self::WorldOccurrenceRefused => (
        "world_occurrence_refused",
        "The durable World occurrence was refused.",
        (ExternalEffect, Escalate)
    ),
    Self::WorldOccurrenceReadmissionRequired => (
        "world_occurrence_readmission_required",
        "Readmit the original World occurrence before proceeding.",
        (Indeterminate, Escalate)
    ),
    Self::BranchProtectionRefused => (
        "branch_protection_refused",
        "The branch's protection changed before the publication was selected.",
        (Authorization, Escalate)
    ),
    Self::SiblingOwnerDenied => (
        "sibling_owner_denied",
        "A sibling owner refused after another component performed.",
        (Conflict, Final)
    ),
    Self::CallerAbandoned => (
        "caller_abandoned",
        "The caller abandoned the World publication after effects were retained.",
        (Cancelled, Final)
    ),
    Self::SettlementPending => (
        "settlement_pending",
        "Settlement of the original World effect is pending.",
        (Conflict, Retry(AfterBackoff))
    ),
    Self::CancellationAfterEffect => (
        "cancellation_after_effect",
        "The World publication was cancelled after an owner effect.",
        (Cancelled, Final)
    ),
    Self::DeadlineAfterEffect => (
        "deadline_after_effect",
        "The World publication deadline elapsed after an owner effect.",
        (DeadlineElapsed, Final)
    ),
    Self::StaleProductHead => (
        "stale_product_head",
        "The expected product head moved before World publication.",
        (Conflict, Retry(AfterBasisAdvance))
    ),
    Self::OwnerLost => (
        "owner_lost",
        "The owner of the unpublished effects is unavailable.",
        (Unavailable, Retry(WithFreshAuthority))
    ),
    Self::CorrespondenceRebindRequired => (
        "correspondence_rebind_required",
        "Rebind the component correspondence to recover the unpublished effects.",
        (Authorization, Reauthorize)
    ),
    Self::DestinationAdmissionDenied => (
        "destination_admission_denied",
        "The performed fork destination could not be admitted.",
        (Conflict, Final)
    ),
    Self::RetentionAdmissionDenied => (
        "retention_admission_denied",
        "Retention admission refused the unpublished effects.",
        (Invariant, Escalate)
    ),
    Self::ProductPublicationLost => (
        "product_publication_lost",
        "The attempted product publication has no settled World occurrence.",
        (Indeterminate, Escalate)
    ),
    Self::RelationalDurabilityUnresolved => (
        "relational_durability_unresolved",
        "Reopen Relational to resolve the original commit fate.",
        (Indeterminate, Escalate)
    ),
});
