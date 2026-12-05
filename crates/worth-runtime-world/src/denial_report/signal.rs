use super::{execution, inherited, Cause};
use worth_execution::report::DenialClass::*;
use worth_execution::report::Disposition::*;
use worth_execution::report::RetryHint::*;
use worth_signal::facade::{branch, durability};

mod branch_denial;
mod conditional;
pub(super) use branch_denial::{basis_observation, basis_readmission};
pub(super) use conditional::{conditional_contract, conditional_installation};

pub(crate) fn signal_advance(cause: &durability::SignalDurableAdvanceDenial) -> Cause<'_> {
    use durability::SignalDurableAdvanceDenial as Denial;
    match cause {
        Denial::Request(request) => inherited(request),
        Denial::Backing(backing) => backing_cause(backing),
        Denial::Medium(medium) => signal_medium(medium),
        Denial::Frame(frame) => signal_frame(frame),
        Denial::Image(image) => signal_image(image),
        Denial::Source(source) => signal_source(source),
        Denial::Readmission(readmission) => signal_readmission(readmission),
        Denial::BranchReserved { .. }
        | Denial::TaskExecuting { .. }
        | Denial::TaskDriving { .. }
        | Denial::TaskCompleting { .. }
        | Denial::CheckpointCaptureInProgress { .. }
        | Denial::CheckpointOriginalsPending { .. }
        | Denial::CompositeAttachmentPending { .. } => ((Conflict, Retry(AfterBackoff)), None),
        Denial::PublicationUnsettled { .. } => ((Indeterminate, Escalate), None),
        Denial::CompositeOwnerAlreadyAttached | Denial::CompletionDelivered { .. } => {
            ((Conflict, Final), None)
        }
        Denial::OwnerUnavailable => ((Unavailable, Retry(WithFreshAuthority)), None),
        Denial::UnknownTask { .. } => ((NotFound, Final), None),
        Denial::CompositeOwnerNotAttached | Denial::CompositeAdmission(_) | Denial::ForeignTask => {
            ((Authorization, Reauthorize), None)
        }
        Denial::PublicationStatePoisoned => ((Defect, Escalate), None),
        Denial::DefinitionSourceMismatch { .. } | Denial::WrongCommittedSubject { .. } => {
            ((Invariant, Escalate), None)
        }
        Denial::CompositePublicationRequired
        | Denial::ConditionalDefinitionPublicationRequired
        | Denial::ConditionalDefinitionMismatch => ((InvalidInput, CorrectInput), None),
        Denial::ConditionalInstallation(denial) => conditional_installation(denial),
        Denial::ConditionalContract(denial) => (conditional_contract(denial), None),
        Denial::Mutation(denial) => branch_denial::mutation(denial),
        Denial::Fork(denial) => branch_denial::fork(denial),
        Denial::DefinitionSectionRefused => ((Unavailable, Final), None),
    }
}

pub(crate) fn signal_retention(
    cause: &branch::SignalBranchRetentionAcquisitionDenial,
) -> Cause<'_> {
    use branch::SignalBranchRetentionAcquisitionDenial as Denial;
    match cause {
        Denial::OwnerUnavailable(owner) => ((Unavailable, Retry(WithFreshAuthority)), Some(owner)),
        Denial::OperationCapacityExhausted { .. } | Denial::CapacityExhausted { .. } => {
            ((Exhausted, Retry(AfterBackoff)), None)
        }
        Denial::IdentityExhausted => ((Exhausted, Final), None),
        Denial::OwnerReentry | Denial::OwnerOperationPanicked => ((Defect, Escalate), None),
        Denial::ForeignBasis => ((Authorization, Reauthorize), None),
        Denial::UnknownBranch { .. }
        | Denial::RetiredBranch { .. }
        | Denial::UnavailableTarget { .. } => ((NotFound, Final), None),
        Denial::DefinitionMismatch { .. } => ((Conflict, Retry(WithFreshAuthority)), None),
    }
}

pub(crate) fn signal_source(cause: &durability::SignalDurableSourceDenial) -> Cause<'_> {
    use durability::SignalDurableSourceDenial as Denial;
    match cause {
        Denial::Retention(retention) => signal_retention(retention),
        Denial::Frame(frame) => signal_frame(frame),
        Denial::Image(image) => signal_image(image),
        Denial::OwnerUnavailable(owner) => ((Unavailable, Retry(WithFreshAuthority)), Some(owner)),
        Denial::HomeIncarnation(denial) => (home_incarnation(denial), None),
        Denial::ForeignOwner | Denial::ForeignBasis => ((Authorization, Reauthorize), None),
        Denial::Readmission(cause) => signal_readmission(cause),
        Denial::SourceNotInstalled => ((NotFound, Final), None),
        Denial::CatalogUnavailable => ((Unavailable, Final), None),
        Denial::Admission(denial) => basis_readmission(denial),
        Denial::Observation(denial) => basis_observation(denial),
        Denial::DescriptorMismatch | Denial::CatalogOrdering => ((Invariant, Escalate), None),
        Denial::CatalogReentry | Denial::CatalogInvariantViolation => ((Defect, Escalate), None),
    }
}

pub(crate) fn signal_source_point(
    cause: &durability::SignalSourcePointReadmissionDenial,
) -> Cause<'_> {
    use durability::SignalSourcePointReadmissionDenial as Denial;
    match cause {
        Denial::Original(original) => signal_readmission(original),
        Denial::Source(source) => signal_source(source),
        Denial::Image(image) => signal_image(image),
        Denial::RetiredOriginal => ((NotFound, Final), None),
    }
}

pub(crate) fn signal_readmission(cause: &durability::SignalOwnerReadmissionDenial) -> Cause<'_> {
    use durability::SignalOwnerReadmissionDenial as Denial;
    match cause {
        Denial::Source(source) => signal_source(source),
        Denial::Medium(medium) => signal_medium(medium),
        Denial::Frame(frame) => signal_frame(frame),
        Denial::Image(image) => signal_image(image),
        Denial::Request(request) => inherited(request),
        Denial::Memory(memory) => ((Exhausted, Final), Some(memory)),
        Denial::OrderedStorage(ordered) => (
            execution::ordered_posture(ordered),
            execution::ordered_source(ordered),
        ),
        Denial::PublicationNotQuiescent(_) => ((Conflict, Retry(AfterBackoff)), None),
        Denial::ProgramAlreadyServing => ((Conflict, Final), None),
        Denial::ForeignOwner => ((Authorization, Reauthorize), None),
        Denial::Capacity { .. } | Denial::MetadataCapacity | Denial::IdentityExhausted => {
            ((Exhausted, Final), None)
        }
        Denial::PublicationStatePoisoned => ((Defect, Escalate), None),
        Denial::OwnerServices(_) | Denial::InstallationRefused(_) => ((Unavailable, Final), None),
        Denial::NoBranches
        | Denial::MissingDefinition(_)
        | Denial::DuplicateDefinition(_)
        | Denial::DuplicateAdvance(_)
        | Denial::MissingAdvance(_)
        | Denial::SourcePointMismatch(_)
        | Denial::MissingBranch(_)
        | Denial::DuplicateBranch(_)
        | Denial::DuplicateBranchName(_)
        | Denial::BranchChainMismatch(_)
        | Denial::SnapshotRequired
        | Denial::MissingSnapshot(_)
        | Denial::DuplicateSnapshot(_)
        | Denial::ConditionalOccurrenceMismatch(_) => ((Invariant, Escalate), None),
    }
}

fn signal_medium(cause: &durability::SignalDurableMediumDenial) -> Cause<'_> {
    use durability::SignalDurableMediumDenial as Denial;
    match cause {
        Denial::Request(request) => inherited(request),
        Denial::Backing(backing) => backing_cause(backing),
        Denial::Frame(frame) => signal_frame(frame),
        Denial::CheckpointBounds(bounds) => signal_readmission(bounds),
        Denial::ForeignOwner | Denial::PublicationRetryOwnerMismatch { .. } => {
            ((Authorization, Reauthorize), None)
        }
        Denial::HomeIncarnation(denial) => (home_incarnation(denial), None),
        Denial::OwnerAlreadyReadmitted(_) => ((Conflict, Final), None),
        Denial::OwnerAdmissionBusy | Denial::PublicationBusy => {
            ((Conflict, Retry(AfterBackoff)), None)
        }
        Denial::OwnerAdmissionPoisoned => ((Defect, Escalate), None),
        Denial::OwnerAdmissionCapacity => ((Exhausted, Final), None),
        Denial::Unavailable => ((Unavailable, Final), None),
        Denial::PublicationUnresolved => ((Indeterminate, Escalate), None),
        Denial::PublicationRetrySubjectMismatch { .. } | Denial::CheckpointSourceBehind { .. } => {
            ((Invariant, Escalate), None)
        }
        Denial::Storage(_) => ((ExternalEffect, Escalate), None),
    }
}

pub(super) fn signal_frame(cause: &durability::SignalDurableFrameDenial) -> Cause<'_> {
    use durability::SignalDurableFrameDenial as Denial;
    match cause {
        Denial::Request(request) => inherited(request),
        Denial::Backing(backing) => backing_cause(backing),
        Denial::Image(image) => signal_image(image),
        Denial::ForeignOwner | Denial::ForeignBranch => ((Authorization, Reauthorize), None),
        Denial::Malformed | Denial::ChecksumMismatch | Denial::SnapshotRequired => {
            ((Defect, Escalate), None)
        }
        Denial::SizeLimit => ((Exhausted, Final), None),
        Denial::UnsupportedVersion(_) => ((InvalidInput, CorrectInput), None),
    }
}

pub(super) fn signal_image(cause: &durability::SignalAuthoredImageDenial) -> Cause<'_> {
    use durability::SignalAuthoredImageDenial as Denial;
    match cause {
        Denial::Request(request) => inherited(request),
        Denial::Backing(backing) => backing_cause(backing),
        Denial::Topology(error) => inherited(error.as_ref()),
        Denial::Malformed | Denial::ChecksumMismatch => ((Defect, Escalate), None),
        Denial::SizeLimit => ((Exhausted, Final), None),
        Denial::ForeignBranch | Denial::ForeignConditionalBinding => {
            ((Authorization, Reauthorize), None)
        }
        Denial::UnsupportedVersion(_)
        | Denial::StorageProfileMismatch { .. }
        | Denial::ReusedNodeIncarnation(_)
        | Denial::LegacyMergeArtifactRetired
        | Denial::TierVocabulary(_) => ((InvalidInput, CorrectInput), None),
        Denial::ConditionalLoweringOwnerMissing
        | Denial::ConditionalNodeMissing
        | Denial::ConditionalDefinitionMissing => ((Invariant, Escalate), None),
        Denial::ConditionalInstallation(denial) => (conditional_contract(denial), None),
    }
}

pub(super) fn backing_cause(backing: &worth_execution::ExecutionRequestArrayDenial) -> Cause<'_> {
    (
        execution::array_posture(backing),
        Some(execution::array_source(backing)),
    )
}

pub(super) fn conditional_service(
    cause: &branch::SignalConditionalServiceExecutionDenial,
) -> Cause<'_> {
    use branch::SignalConditionalServiceExecutionDenial as Denial;
    match cause {
        Denial::OwnerUnavailable(owner) => ((Unavailable, Retry(WithFreshAuthority)), Some(owner)),
        Denial::SlotAdmission(error) => inherited(error),
        Denial::ObservationAdmission(error) => {
            (conditional::observation_admission(error), Some(error))
        }
        Denial::StaleBasisAdmission => ((Conflict, Retry(WithFreshAuthority)), None),
        Denial::SlotBusy => ((Conflict, Retry(AfterBackoff)), None),
        Denial::DefinitionReadmissionRequired => ((Indeterminate, Escalate), None),
        Denial::EvaluationIdentityExhausted | Denial::AdmissionCapacityExhausted => {
            ((Exhausted, Final), None)
        }
        Denial::OwnerAdmission(denial) => basis_observation(denial),
        Denial::AdmissionUnavailable => ((Unavailable, Final), None),
        Denial::NestedOperationScopeMismatch | Denial::SourceAuthorityMismatch => {
            ((Authorization, Reauthorize), None)
        }
        Denial::DefinitionMismatch
        | Denial::MissingSourceEvidence
        | Denial::UnexpectedSourceEvidence => ((InvalidInput, CorrectInput), None),
        Denial::SlotPoisoned | Denial::UnconsumedUnwind => ((Defect, Escalate), None),
    }
}

fn home_incarnation(cause: &worth_proof::HomeIncarnationDenial) -> super::Posture {
    use worth_proof::HomeIncarnationDenial as Denial;
    match cause {
        Denial::ForeignHome => (Authorization, Reauthorize),
        Denial::StaleIncarnation => (Conflict, Retry(WithFreshAuthority)),
    }
}
