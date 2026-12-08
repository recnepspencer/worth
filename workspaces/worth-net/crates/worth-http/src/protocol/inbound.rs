use worth_query_host::facade::primary_graph::{
    WorthQueryInboundAdmissionDenial as Denial,
    WorthQueryInboundVerificationDenial as Verification, WorthQueryProviderSessionDenialKind,
};

use super::{HttpDisclosurePosture, ProblemDetails};

pub(crate) fn inbound_refusal(denial: Denial, disclosure: HttpDisclosurePosture) -> ProblemDetails {
    match denial {
        Denial::ExecutionDenied(cause) => ProblemDetails::from_report(&cause, disclosure),
        Denial::PublicationExecutionDenied {
            kind: WorthQueryProviderSessionDenialKind::StorageUnavailable(_),
            ..
        } => ProblemDetails::storage_unavailable(),
        Denial::PublicationExecutionDenied { kind, .. } => {
            ProblemDetails::from_report(&kind, disclosure)
        }
        Denial::PublicationExecutionControlStopped { kind, .. } => {
            ProblemDetails::from_report(&kind, disclosure)
        }
        Denial::OwnerReadDenied(cause) => ProblemDetails::from_report(&cause, disclosure),
        Denial::Verification(Verification::AuthenticationFailed | Verification::Expired)
        | Denial::Expired
        | Denial::SourceRetired
        | Denial::SourceRevoked => ProblemDetails::forbidden(disclosure),
        Denial::Verification(Verification::Malformed | Verification::UnsupportedVersion)
        | Denial::IncompatibleMeaning
        | Denial::ValidityWindowExceeded => ProblemDetails::bad_request(),
        Denial::Oversized | Denial::Verification(Verification::Oversized) => {
            ProblemDetails::too_large()
        }
        Denial::CapacityExhausted
        | Denial::Verification(Verification::WorkExhausted)
        | Denial::PublicationAllocationDenied { .. }
        | Denial::PublicationInputDirectoryAllocationDenied { .. }
        | Denial::PublicationStagingCardinalityOverflow => ProblemDetails::work_exhausted(),
        Denial::UnknownCorrelation
        | Denial::EnvironmentIsolated(_)
        | Denial::OriginalDispatchHasNoInboundSupport => ProblemDetails::missing(),
        Denial::MessageIdentityConflict
        | Denial::CorrelationAlreadyOwned
        | Denial::RecoveryStaleProduct => ProblemDetails::conflict(),
        Denial::AuthenticatedPermanent(_) => ProblemDetails::domain_denied(),
        Denial::TimeUnavailable
        | Denial::RetryBeforeAcceptance
        | Denial::TerminalCleanupUnavailable
        | Denial::PublicationInProgress
        | Denial::PublicationRetryRequired
        | Denial::RecoveryUnavailable
        | Denial::Verification(Verification::SourceUnavailable | Verification::TimeUnavailable) => {
            ProblemDetails::unavailable()
        }
        Denial::ForeignOwner | Denial::ForeignVerifier | Denial::UnsupportedOutbox => {
            ProblemDetails::internal()
        }
    }
}
