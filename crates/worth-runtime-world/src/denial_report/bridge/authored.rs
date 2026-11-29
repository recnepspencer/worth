//! Project authored Bridge refusals while preserving borrowed owner errors.

use super::conditional;
use crate::denial_report::{inherited, signal, Cause, Posture};
use worth_execution::report::{DenialClass::*, Disposition::*, RetryHint::*};
use worth_runtime_bridge::facade::{
    BridgeAuthoredBranchDenial, BridgeAuthoredProviderDenial, BridgeAuthoredReadmissionDenial,
    BridgeAuthoredSectionDenial, BridgeCorrespondenceDenialKind,
};

pub(super) fn branch_posture(cause: &BridgeAuthoredBranchDenial) -> Posture {
    use BridgeAuthoredBranchDenial as Denial;
    match cause {
        Denial::Stopped { .. } => (Unavailable, Retry(WithFreshAuthority)),
        Denial::UnknownBranch { .. } => (NotFound, Final),
        Denial::Poisoned { .. } => (Defect, Escalate),
        Denial::ReadmissionRequired { .. } => (Indeterminate, Escalate),
        Denial::RegistryContactHeld { .. }
        | Denial::ForkReserved { .. }
        | Denial::ForkPreparing { .. }
        | Denial::ProjectionContactHeld { .. }
        | Denial::Preparing { .. }
        | Denial::Pending { .. } => (Conflict, Retry(AfterBackoff)),
    }
}

pub(super) fn section(cause: &BridgeAuthoredSectionDenial) -> Cause<'_> {
    use BridgeAuthoredSectionDenial as Denial;
    match cause {
        Denial::Request(request) => inherited(request),
        Denial::Backing(backing) => signal::backing_cause(backing),
        Denial::SignalCarrier(frame) => signal::signal_frame(frame),
        Denial::SignalImage(image) => signal::signal_image(image),
        Denial::Provider(denial) => provider(denial),
        Denial::Malformed | Denial::ChecksumMismatch | Denial::SemanticContractEncoding => {
            ((Defect, Escalate), None)
        }
        Denial::SizeLimit => ((Exhausted, Final), None),
        Denial::ForeignBranch => ((Authorization, Reauthorize), None),
        Denial::UnsupportedVersion(_) | Denial::SourceProfileRequired => {
            ((InvalidInput, CorrectInput), None)
        }
        Denial::SignalDefinitionMismatch => ((Invariant, Escalate), None),
    }
}

pub(super) fn readmission(cause: &BridgeAuthoredReadmissionDenial) -> Cause<'_> {
    use BridgeAuthoredReadmissionDenial as Denial;
    match cause {
        Denial::Section(denial) => section(denial),
        Denial::Signal(denial) => signal::signal_readmission(denial),
        Denial::Source(denial) => signal::signal_source(denial),
        Denial::Conditional(denial) => (conditional::posture(denial), None),
        Denial::Provider(denial) => provider(denial),
        Denial::Memory(denial) => ((Exhausted, Final), Some(denial)),
        Denial::SignalNode(error) => inherited(error.as_ref()),
        Denial::Correspondence(kind) => (correspondence_posture(kind), None),
        Denial::SemanticBindingMismatch(_)
        | Denial::AliasedBindings { .. }
        | Denial::ConditionalDefinitionMismatch => ((Invariant, Escalate), None),
        Denial::SourceProfileMismatch | Denial::UnsupportedProgramFamily => {
            ((InvalidInput, CorrectInput), None)
        }
        Denial::MissingBridgeSection => ((NotFound, Final), None),
        Denial::FreshBindingUnavailable => ((Unavailable, Retry(WithFreshAuthority)), None),
    }
}

fn provider(cause: &BridgeAuthoredProviderDenial) -> Cause<'_> {
    use worth_foundational::facade::AuthoredProviderReconstructionDenial as Owner;
    use BridgeAuthoredProviderDenial as Denial;
    match cause {
        Denial::Request(request) => inherited(request),
        Denial::MissingDecoder(_) => ((NotFound, Final), None),
        Denial::AmbiguousDecoder(_) | Denial::DescriptionMismatch(_) => {
            ((Invariant, Escalate), None)
        }
        Denial::MemoryOnlyRole(_)
        | Denial::UnsupportedVersion(_)
        | Denial::InvalidPayload
        | Denial::Owner(Owner::UnsupportedVersion(_) | Owner::MalformedPayload) => {
            ((InvalidInput, CorrectInput), None)
        }
        Denial::Owner(Owner::ForeignProtocol) => ((Authorization, Reauthorize), None),
        Denial::Owner(Owner::FreshBindingUnavailable) => {
            ((Unavailable, Retry(WithFreshAuthority)), None)
        }
    }
}

fn correspondence_posture(cause: &BridgeCorrespondenceDenialKind) -> Posture {
    use BridgeCorrespondenceDenialKind as Kind;
    match cause {
        Kind::CapacityExhausted => (Exhausted, Final),
        Kind::SlotAlreadyOwned => (Conflict, Final),
        Kind::MissingMapping | Kind::PortableDependencyNotInstalled => (NotFound, Final),
        Kind::MissingOrStaleSignalNode | Kind::StaleSourceInstallation => {
            (Conflict, Retry(WithFreshAuthority))
        }
        Kind::PortableDependencyNotOwnedByOperation
        | Kind::GraphParticipationNotOwnedByOperation => (Authorization, Reauthorize),
        Kind::MappingSemanticMismatch
        | Kind::AmbiguousMapping
        | Kind::SignalNodeContractMismatch
        | Kind::AuthoritativeSourceMismatch
        | Kind::CommittedPatchRequestMismatch => (Invariant, Escalate),
        Kind::InvalidPortableDependency
        | Kind::ProjectionMaskNotAdmitted
        | Kind::EmptyTargetSet
        | Kind::DuplicateTarget
        | Kind::SharedSlotRequiresDeclaredWidening
        | Kind::MixedGraphTargetSet => (InvalidInput, CorrectInput),
    }
}
