//! Signal refusals of conditional contracts, installation, and observation.

use super::basis_observation;
use crate::denial_report::{inherited, Cause, Posture};
use worth_execution::report::{DenialClass::*, Disposition::*, RetryHint::*};
use worth_signal::facade::{
    branch::SignalConditionalInstallationExtensionDenial, SignalConditionalContractDenial,
    SignalObservationAdmissionDenial,
};

pub(in crate::denial_report) fn conditional_contract(
    cause: &SignalConditionalContractDenial,
) -> Posture {
    use SignalConditionalContractDenial as Denial;
    match cause {
        Denial::ForeignGraph | Denial::ForeignLoweringOwner => (Authorization, Reauthorize),
        Denial::StaleNode => (Conflict, Retry(WithFreshAuthority)),
        Denial::GenerationExhausted | Denial::OccurrenceExhausted => (Exhausted, Final),
    }
}

pub(in crate::denial_report) fn conditional_installation(
    cause: &SignalConditionalInstallationExtensionDenial,
) -> Cause<'_> {
    use SignalConditionalInstallationExtensionDenial as Denial;
    match cause {
        Denial::OwnerUnavailable(owner) => ((Unavailable, Retry(WithFreshAuthority)), Some(owner)),
        Denial::OwnerAdmission(cause) => basis_observation(cause),
        Denial::ForeignBasis | Denial::ForeignService | Denial::TransactionScopeMismatch => {
            ((Authorization, Reauthorize), None)
        }
        Denial::StaleBasis { .. } | Denial::StaleCell | Denial::TargetGenerationMismatch { .. } => {
            ((Conflict, Retry(WithFreshAuthority)), None)
        }
        Denial::DefinitionMismatch | Denial::SuccessorBindingMismatch => {
            ((InvalidInput, CorrectInput), None)
        }
        Denial::TargetUnavailable => ((NotFound, Final), None),
        Denial::CapacityExhausted | Denial::RetentionUnavailable => {
            ((Exhausted, Retry(AfterBackoff)), None)
        }
        Denial::WorkExhausted { .. } | Denial::PublicationOrdinalExhausted => {
            ((Exhausted, Final), None)
        }
        Denial::SignalMutation(error) => inherited(error),
    }
}

pub(super) fn observation_admission(cause: &SignalObservationAdmissionDenial) -> Posture {
    use SignalObservationAdmissionDenial as Denial;
    match cause {
        Denial::EmptyRequest => (InvalidInput, CorrectInput),
        Denial::SessionAlreadyActive => (Conflict, Retry(AfterBackoff)),
    }
}
