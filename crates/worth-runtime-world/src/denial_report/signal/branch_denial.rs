//! Project branch operation and basis refusals into the World report.

use super::signal_retention;
use crate::denial_report::{inherited, Cause};
use worth_execution::report::{DenialClass::*, Disposition::*, RetryHint::*};
use worth_signal::facade::branch;

pub(super) fn mutation(cause: &branch::SignalBranchAdvanceDenial) -> Cause<'_> {
    use branch::{SignalBranchAdvanceDenial as Denial, SignalBranchAdvanceEngineDenial as Engine};
    match cause {
        Denial::OwnerUnavailable(owner) => ((Unavailable, Retry(WithFreshAuthority)), Some(owner)),
        Denial::OperationCapacityExhausted { .. } => ((Exhausted, Retry(AfterBackoff)), None),
        Denial::OwnerReentry
        | Denial::OwnerCellMisuse { .. }
        | Denial::QuarantinedBranch { .. } => ((Defect, Escalate), None),
        Denial::CancelledNoMovement => ((Cancelled, Final), None),
        Denial::UnknownBranch { .. }
        | Denial::RetiredBranch { .. }
        | Denial::MutationDeniedNoMovement {
            denial: Engine::UnknownTargetBranch { .. },
        } => ((NotFound, Final), None),
        Denial::RetirementInProgress { .. } => ((Conflict, Retry(AfterBackoff)), None),
        Denial::BasisMismatch { .. }
        | Denial::MutationDeniedNoMovement {
            denial: Engine::StaleTargetHead,
        } => ((Conflict, Retry(WithFreshAuthority)), None),
        Denial::ConditionalDefinitionPublicationMismatch
        | Denial::MutationDeniedNoMovement {
            denial:
                Engine::ActiveBranchTarget { .. }
                | Engine::CrossBranchHead { .. }
                | Engine::CanonicalBasisMismatch,
        } => ((InvalidInput, CorrectInput), None),
        Denial::RetentionUnavailable { denial } => signal_retention(denial),
        Denial::MutationFailedNoMovement { error } => inherited(error),
    }
}

pub(super) fn fork(cause: &branch::SignalBranchForkOperationDenial) -> Cause<'_> {
    use branch::SignalBranchForkOperationDenial as Denial;
    match cause {
        Denial::OwnerUnavailable(owner) => ((Unavailable, Retry(WithFreshAuthority)), Some(owner)),
        Denial::OperationCapacityExhausted { .. }
        | Denial::LiveBranchCapacityExhausted { .. }
        | Denial::ReservationCapacityExhausted { .. } => ((Exhausted, Retry(AfterBackoff)), None),
        Denial::BranchIdentityExhausted => ((Exhausted, Final), None),
        Denial::OwnerReentry
        | Denial::OwnerCellMisuse { .. }
        | Denial::QuarantinedBranch { .. } => ((Defect, Escalate), None),
        Denial::CancelledNoMovement => ((Cancelled, Final), None),
        Denial::UnknownBranch { .. } | Denial::RetiredBranch { .. } => ((NotFound, Final), None),
        Denial::RetirementInProgress { .. } | Denial::NameAlreadyReserved => {
            ((Conflict, Retry(AfterBackoff)), None)
        }
        Denial::NameAlreadyInstalled => ((Conflict, CorrectInput), None),
        Denial::BasisMismatch { .. } => ((Conflict, Retry(WithFreshAuthority)), None),
        Denial::InvalidIdentity { .. } => ((InvalidInput, CorrectInput), None),
        Denial::RetentionUnavailable { denial } => signal_retention(denial),
        Denial::OwnerDeniedNoMovement { error } => inherited(error),
    }
}

pub(in crate::denial_report) fn basis_observation(
    cause: &branch::SignalBranchBasisObservationDenial,
) -> Cause<'_> {
    use branch::SignalBranchBasisObservationDenial as Denial;
    match cause {
        Denial::OwnerUnavailable(owner) => ((Unavailable, Retry(WithFreshAuthority)), Some(owner)),
        Denial::OperationCapacityExhausted { .. } => ((Exhausted, Retry(AfterBackoff)), None),
        Denial::OwnerReentry
        | Denial::OwnerCellMisuse { .. }
        | Denial::QuarantinedBranch { .. }
        | Denial::OwnerInvariantViolation { .. } => ((Defect, Escalate), None),
        Denial::UnknownBranch { .. } | Denial::RetiredBranch { .. } => ((NotFound, Final), None),
        Denial::RetirementInProgress { .. } => ((Conflict, Retry(AfterBackoff)), None),
        Denial::ManagedReferenceDenied { denial } => managed_reference(denial),
        Denial::InvalidOwnerObservation { error } => inherited(error),
        Denial::RetentionUnavailable { denial } => signal_retention(denial),
    }
}

pub(in crate::denial_report) fn basis_readmission(
    cause: &branch::SignalBranchBasisReadmissionDenial,
) -> Cause<'_> {
    use branch::SignalBranchBasisReadmissionDenial as Denial;
    match cause {
        Denial::OwnerUnavailable(owner) => ((Unavailable, Retry(WithFreshAuthority)), Some(owner)),
        Denial::OperationCapacityExhausted { .. } | Denial::UnavailableRetention { .. } => {
            ((Exhausted, Retry(AfterBackoff)), None)
        }
        Denial::RetentionIdentityExhausted => ((Exhausted, Final), None),
        Denial::OwnerReentry
        | Denial::OwnerCellMisuse { .. }
        | Denial::QuarantinedBranch { .. }
        | Denial::OwnerInvariantViolation { .. } => ((Defect, Escalate), None),
        Denial::UnknownBranch { .. }
        | Denial::RetiredBranch { .. }
        | Denial::UnavailableSnapshot { .. } => ((NotFound, Final), None),
        Denial::RetirementInProgress { .. } => ((Conflict, Retry(AfterBackoff)), None),
        Denial::LifecycleMismatch
        | Denial::DefinitionMismatch { .. }
        | Denial::ReferenceMismatch { .. } => ((Conflict, Retry(WithFreshAuthority)), None),
        Denial::OwnerMismatch { .. } => ((Authorization, Reauthorize), None),
        Denial::UnsupportedDescriptorVersion { .. } => ((InvalidInput, CorrectInput), None),
        Denial::ManagedReferenceDenied { denial } => managed_reference(denial),
    }
}

fn managed_reference(cause: &branch::ManagedSignalBranchReferenceAdmissionDenial) -> Cause<'_> {
    use branch::ManagedSignalBranchReferenceAdmissionDenial as Denial;
    match cause {
        Denial::OwnerUnavailable(owner) => ((Unavailable, Retry(WithFreshAuthority)), Some(owner)),
        Denial::OperationCapacityExhausted { .. } => ((Exhausted, Retry(AfterBackoff)), None),
        Denial::OwnerReentry | Denial::OwnerCellMisuse | Denial::OwnerInvariantViolation => {
            ((Defect, Escalate), None)
        }
        Denial::ForeignOwner => ((Authorization, Reauthorize), None),
        Denial::BranchLifecycleEnded => ((NotFound, Final), None),
        Denial::BranchRetirementInProgress => ((Conflict, Retry(AfterBackoff)), None),
        Denial::BranchIncarnationReplaced => ((Conflict, Retry(WithFreshAuthority)), None),
    }
}
