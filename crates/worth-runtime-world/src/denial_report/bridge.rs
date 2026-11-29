use super::{inherited, signal_advance, Cause, Posture};
use worth_execution::report::DenialClass::*;
use worth_execution::report::Disposition::*;
use worth_execution::report::RetryHint::*;
use worth_runtime_bridge::facade::{
    BridgeDurableDefinitionPublicationDenial, BridgeDurableForkPublicationDenial,
    RuntimeWorldBaselineRefusal, RuntimeWorldCorrespondenceAdmissionDenial,
};

mod authored;
mod conditional;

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
        Denial::Branch(denial) => (authored::branch_posture(denial), None),
        Denial::Conditional(denial) => (conditional::posture(denial), None),
        Denial::Readmission(denial) => authored::readmission(denial),
        Denial::Section(denial) => authored::section(denial),
    }
}

pub(crate) fn bridge_fork(cause: &BridgeDurableForkPublicationDenial) -> Cause<'_> {
    use BridgeDurableForkPublicationDenial as Denial;
    match cause {
        Denial::Signal(signal) => signal_advance(signal),
        Denial::TargetOccupied { .. } => ((Conflict, Final), None),
        Denial::SourceChanged => ((Conflict, Retry(WithFreshAuthority)), None),
        Denial::Branch(denial) => (authored::branch_posture(denial), None),
        Denial::Readmission(denial) => authored::readmission(denial),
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
        Denial::Signal(Queue::Queue(denial)) => (queue_posture(denial.class()), None),
        Denial::Signal(Queue::SafePoint(denial)) => {
            use worth_signal::facade::ResourceSafePointObservationDenialClass as Class;
            let posture = match denial.class() {
                Class::RequestUnavailable | Class::QueueUnavailable => (NotFound, Final),
            };
            (posture, None)
        }
    }
}

fn queue_posture(class: worth_signal::facade::ResourceManagedQueueDenialClass) -> Posture {
    use worth_signal::facade::ResourceManagedQueueDenialClass as Class;
    match class {
        Class::ZeroCapacity | Class::ZeroMutationWidth => (InvalidInput, CorrectInput),
        Class::RequestUnavailable | Class::QueueUnavailable => (NotFound, Final),
        Class::RequestNotActive | Class::QueueAlreadyBound => (Conflict, Final),
        Class::BindingMismatch => (Authorization, Reauthorize),
        Class::CapacityExceeded => (Exhausted, Retry(AfterBackoff)),
        Class::DepthUnderflow => (Defect, Escalate),
    }
}
