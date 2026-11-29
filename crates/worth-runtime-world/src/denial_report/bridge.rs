use super::{inherited, signal_advance, Cause, Posture};
use worth_execution::report::DenialClass::*;
use worth_execution::report::Disposition::*;
use worth_execution::report::RetryHint::*;
use worth_runtime_bridge::facade::{
    BridgeDurableDefinitionPublicationDenial, BridgeDurableForkPublicationDenial,
    RuntimeWorldBaselineRefusal, RuntimeWorldCorrespondenceAdmissionDenial,
};

pub(crate) fn correspondence_posture(cause: &RuntimeWorldCorrespondenceAdmissionDenial) -> Posture {
    use RuntimeWorldCorrespondenceAdmissionDenial as Denial;
    match cause {
        Denial::ForeignBridgeRuntime { .. } => (Authorization, Reauthorize),
        Denial::InstalledCorrespondenceNotCurrent | Denial::InstalledGenerationDrift { .. } => {
            (Conflict, Retry(WithFreshAuthority))
        }
        Denial::AuthoredOwnerUnavailable => (Unavailable, Retry(WithFreshAuthority)),
        Denial::SignalBranchBasisRequired => (InvalidInput, CorrectInput),
        Denial::AuthoredBranchUnavailable { .. } => (NotFound, Final),
    }
}

pub(crate) fn bridge_baseline(cause: &RuntimeWorldBaselineRefusal) -> Cause<'_> {
    use RuntimeWorldBaselineRefusal as Denial;
    match cause {
        Denial::Request(request) => inherited(request),
        Denial::Description | Denial::RecordedMeaningMismatch => ((Invariant, Escalate), None),
        Denial::UnsupportedVersion { .. } => ((InvalidInput, CorrectInput), None),
        Denial::RegisteredSourceRequired
        | Denial::BaselineCorrespondenceRequired
        | Denial::SignalGraphBasisRequired => ((Authorization, Reauthorize), None),
        Denial::CurrentBasisRequired => ((Conflict, Retry(WithFreshAuthority)), None),
    }
}

pub(crate) fn bridge_definition(cause: &BridgeDurableDefinitionPublicationDenial) -> Cause<'_> {
    use BridgeDurableDefinitionPublicationDenial as Denial;
    match cause {
        Denial::Signal(signal) => signal_advance(signal),
        Denial::NotCurrent { .. } | Denial::IdentityOrCorrespondenceChanged => {
            ((Conflict, Retry(WithFreshAuthority)), None)
        }
        Denial::ProjectionSlotOccupied { .. } => ((Conflict, Retry(AfterBackoff)), None),
        Denial::SourceBasisMismatch | Denial::PlannedLegChanged => ((Invariant, Escalate), None),
        Denial::Branch(_)
        | Denial::Conditional(_)
        | Denial::Readmission(_)
        | Denial::Section(_) => ((Unavailable, Final), None),
    }
}

pub(crate) fn bridge_fork(cause: &BridgeDurableForkPublicationDenial) -> Cause<'_> {
    use BridgeDurableForkPublicationDenial as Denial;
    match cause {
        Denial::Signal(signal) => signal_advance(signal),
        Denial::TargetOccupied { .. } => ((Conflict, Final), None),
        Denial::SourceChanged => ((Conflict, Retry(WithFreshAuthority)), None),
        Denial::Branch(_) | Denial::Readmission(_) => ((Unavailable, Final), None),
    }
}

pub(crate) fn async_request_posture(
    rejection: &worth_runtime_bridge::facade::BridgeAsyncRequestIdentityRejection,
) -> Posture {
    use worth_runtime_bridge::facade::BridgeAsyncRequestIdentityRejectionKind as Kind;

    match rejection.kind() {
        Kind::FamilyKindMismatch
        | Kind::LoweringIdentityMismatch
        | Kind::SubscriptionInstanceRequired
        | Kind::SubscriptionInstanceUnexpected
        | Kind::PreviewBasisSubscriptionInstanceMismatch => (InvalidInput, CorrectInput),
        Kind::SignalRuntimeThreadAffinityViolation => (Authorization, Reauthorize),
        Kind::SignalRequestAdmissionRejected => (Unavailable, Final),
        Kind::SignalAsyncRequestBlocked => (Conflict, Retry(AfterBackoff)),
        Kind::InFlightRequestMissing => (NotFound, Final),
    }
}

pub(crate) fn managed_async(
    denial: &worth_runtime_bridge::facade::BridgeOwnedAsyncManagedDenial,
) -> Cause<'_> {
    use worth_runtime_bridge::facade::BridgeOwnedAsyncManagedDenial as Denial;
    use worth_signal::facade::branch::SignalOwnedAsyncQueueDenial as Queue;
    match denial {
        Denial::ForeignOwner => ((Authorization, Reauthorize), None),
        Denial::QueueUnavailable | Denial::Signal(Queue::QueueUnavailable) => {
            ((Unavailable, Final), None)
        }
        Denial::RequestUnavailable | Denial::ProvenanceUnavailable => ((NotFound, Final), None),
        Denial::Request(rejection) => (async_request_posture(rejection), None),
        Denial::ProgressDenied
        | Denial::Signal(Queue::QueueNotDrained { .. } | Queue::CleanupPending) => {
            ((Conflict, Retry(AfterBackoff)), None)
        }
        Denial::Completion(_) | Denial::Lineage(_) => ((InvalidInput, CorrectInput), None),
        Denial::Service(denial) | Denial::Signal(Queue::Service(denial)) => {
            super::signal::conditional_service(denial)
        }
        Denial::Signal(Queue::ReleaseRequired) => ((Conflict, Final), None),
        Denial::Signal(Queue::Queue(_) | Queue::SafePoint(_)) => ((Unavailable, Final), None),
    }
}
