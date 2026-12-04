//! An accepted occurrence reports the cause without changing retry custody.
use super::WorthQueryInboundAdmissionDenial as Denial;
use worth_query_execution_contracts::facade::WorthQueryInboundPendingReason as Pending;
impl Denial {
    pub fn pending_reason(self) -> Pending {
        match self {
            Denial::ExecutionDenied(cause) => Pending::ExecutionRequest(cause),
            Denial::PublicationExecutionDenied { stage, kind } => {
                Pending::ExecutionDenied { stage, kind }
            }
            Denial::PublicationExecutionControlStopped { stage, kind } => {
                Pending::ExecutionControlStopped { stage, kind }
            }
            Denial::PublicationAllocationDenied {
                stage,
                kind,
                requested_payload_bytes,
            } => Pending::AllocationDenied {
                stage,
                kind,
                requested_payload_bytes,
            },
            Denial::PublicationStagingCardinalityOverflow => Pending::StagingCardinalityOverflow,
            Denial::PublicationInputDirectoryAllocationDenied { requested_batches } => {
                Pending::InputDirectoryAllocationDenied { requested_batches }
            }
            Denial::SourceRevoked => Pending::SourceRevoked,
            Denial::TerminalCleanupUnavailable => Pending::TerminalCleanupUnavailable,
            Denial::RecoveryUnavailable => Pending::RecoveryUnavailable,
            Denial::CorrelationAlreadyOwned => Pending::CorrelationConflict,
            Denial::ForeignVerifier
            | Denial::Oversized
            | Denial::Verification(_)
            | Denial::IncompatibleMeaning
            | Denial::Expired
            | Denial::ValidityWindowExceeded
            | Denial::TimeUnavailable
            | Denial::UnknownCorrelation
            | Denial::RetryBeforeAcceptance
            | Denial::ForeignOwner
            | Denial::OriginalDispatchHasNoInboundSupport
            | Denial::UnsupportedOutbox
            | Denial::EnvironmentIsolated(_)
            | Denial::MessageIdentityConflict
            | Denial::AuthenticatedPermanent(_)
            | Denial::CapacityExhausted
            | Denial::PublicationInProgress
            | Denial::PublicationRetryRequired
            | Denial::RecoveryStaleProduct
            | Denial::SourceRetired
            | Denial::OwnerReadDenied(_) => Pending::OwnerRetryRequired,
        }
    }
}

mod court_doors_for_test;
