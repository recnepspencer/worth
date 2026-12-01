use super::{execution, inherited, Cause};
use worth_execution::report::DenialClass::*;
use worth_execution::report::Disposition::*;
use worth_execution::report::Reportable;
use worth_execution::report::RetryHint::*;
use worth_relational::facade::{branch, durability};

pub(crate) fn recorded_component(cause: &branch::RelationalRecordedComponentRefusal) -> Cause<'_> {
    use branch::RelationalRecordedComponentRefusal as Denial;
    match cause {
        Denial::Request(request) => inherited(request),
        Denial::Basis(basis) => inherited(basis),
        Denial::Source(source) => (recovery_stop_posture(source), Some(source)),
        Denial::PayloadBacking(backing) => (
            execution::array_posture(backing),
            Some(execution::array_source(backing)),
        ),
        Denial::MissingPerformedCommit { .. } => ((NotFound, Final), None),
        Denial::Frame(_) | Denial::CanonicalMismatch { .. } | Denial::PayloadEncoding { .. } => {
            ((Invariant, Escalate), None)
        }
    }
}

pub(crate) fn native_branch_retirement(
    cause: &branch::RelationalBranchBasisRetirementDenial,
) -> Cause<'_> {
    use branch::RelationalBranchBasisRetirementDenial as Denial;
    match cause {
        Denial::Execution(request) => inherited(request),
        Denial::ForeignOwner => ((Authorization, Reauthorize), None),
        Denial::Busy => ((Conflict, Retry(AfterBackoff)), None),
    }
}

pub(crate) fn native_fork(cause: &durability::RelationalForkReadmissionCause) -> Cause<'_> {
    use durability::RelationalForkReadmissionCause as Denial;
    match cause {
        Denial::Request(request) => inherited(request),
        Denial::Component(component) => native_component(component),
        Denial::ForeignRuntime => ((Authorization, Reauthorize), None),
        Denial::OwnerUnavailable => ((Unavailable, Retry(WithFreshAuthority)), None),
        Denial::MissingOriginal(_) => ((NotFound, Final), None),
        Denial::AssociationMismatch
        | Denial::ArtifactDigestMismatch
        | Denial::NotFork
        | Denial::SourceMismatch
        | Denial::TargetMismatch => ((Invariant, Escalate), None),
    }
}

pub(crate) fn native_component(
    cause: &durability::RefusedRelationalRecordedComponent,
) -> Cause<'_> {
    use durability::RelationalRecordedComponentAdmissionCause as Denial;
    match cause.cause() {
        Denial::Request(request) => inherited(request),
        Denial::Basis(basis) => inherited(basis),
        Denial::Source(source) => (recovery_stop_posture(source), Some(source)),
        Denial::ForeignRecoveryRuntime => ((Authorization, Reauthorize), None),
        Denial::OwnerUnavailable => ((Unavailable, Retry(WithFreshAuthority)), None),
        Denial::MissingRecoveredImage => ((NotFound, Final), None),
        Denial::RecordedTargetMismatch | Denial::MemoryOnly | Denial::CanonicalEncoding { .. } => {
            ((Invariant, Escalate), None)
        }
    }
}

pub(crate) fn native_discovery(cause: &durability::RelationalAssociatedEffectRefusal) -> Cause<'_> {
    use durability::RelationalAssociatedEffectRefusal as Denial;
    match cause {
        Denial::Recovery(stop) => (recovery_stop_posture(stop), Some(stop)),
        Denial::OwnerUnavailable => ((Unavailable, Retry(WithFreshAuthority)), None),
        Denial::ForeignRuntime => ((Authorization, Reauthorize), None),
        Denial::MissingDiscovery { .. } => ((NotFound, Final), None),
        Denial::CatalogSubjectChanged => ((Conflict, Retry(WithFreshAuthority)), None),
        Denial::MissingSettlementEvidence => ((Indeterminate, Escalate), None),
        Denial::AssociatedMemory { .. } | Denial::SubjectMismatch => ((Invariant, Escalate), None),
    }
}

pub(crate) fn native_publication(
    cause: &durability::RefusedRelationalPublicationReadmission,
) -> Cause<'_> {
    use durability::RelationalRecoveredPublicationAdmissionCause as Denial;
    match cause.cause() {
        Denial::Request(request) => inherited(request),
        Denial::Retention(basis) => inherited(basis),
        Denial::Component(component) => native_component(component),
        Denial::ForeignRecoveryRuntime => ((Authorization, Reauthorize), None),
        Denial::OwnerUnavailable => ((Unavailable, Retry(WithFreshAuthority)), None),
        Denial::MissingOriginalPredecessor => ((NotFound, Final), None),
        Denial::PendingSettlement => ((Conflict, Retry(AfterBackoff)), None),
        Denial::MissingSettlementEvidence | Denial::IncompleteCustody => {
            ((Indeterminate, Escalate), None)
        }
        Denial::SubjectMismatch | Denial::AdmissionImage(_) => ((Invariant, Escalate), None),
    }
}

pub(crate) fn native_successor(
    cause: &durability::RelationalRecordedSuccessorRefusal,
) -> Cause<'_> {
    use durability::RelationalRecordedSuccessorRefusal as Denial;
    match cause {
        Denial::Request(request) => inherited(request),
        Denial::Description(component) => recorded_component(component),
        Denial::ForeignRecoveryRuntime => ((Authorization, Reauthorize), None),
        Denial::OwnerUnavailable => ((Unavailable, Retry(WithFreshAuthority)), None),
        Denial::MissingRecoveredImage => ((NotFound, Final), None),
        Denial::SubjectMismatch
        | Denial::AmbiguousRecoveredImage
        | Denial::CanonicalEncoding { .. } => ((Invariant, Escalate), None),
    }
}

pub(crate) fn native_service_retirement(
    cause: &branch::RelationalOwnerServiceRetirementDenial,
) -> Cause<'_> {
    use branch::RelationalOwnerServiceRetirementDenial as Denial;
    use durability::RelationalMediumRetirementDenial as Medium;
    match cause {
        Denial::ForeignOwner | Denial::Medium(Medium::ForeignSource) => {
            ((Authorization, Reauthorize), None)
        }
        Denial::Medium(Medium::Execution(request)) => inherited(request),
        Denial::Medium(Medium::Busy | Medium::SharedBinding | Medium::TransitionReaderAttached) => {
            ((Conflict, Retry(AfterBackoff)), None)
        }
        Denial::Medium(Medium::MediumMoved) => ((Conflict, Retry(WithFreshAuthority)), None),
        Denial::Medium(Medium::MissingBinding | Medium::Unsupported) => {
            ((Unavailable, Final), None)
        }
    }
}

pub(crate) fn publication_admission(
    cause: &worth_relational::facade::mvcc::RelationalPublicationDenial,
) -> super::Posture {
    use worth_relational::facade::mvcc::RelationalPublicationDenial as Denial;
    match cause {
        Denial::CutoverDeadlineElapsed => (DeadlineElapsed, Final),
        Denial::IndexDefinitionPublicationContended => (Conflict, Retry(AfterBackoff)),
        Denial::StaleIndexDefinitions
        | Denial::StaleConfigurationEpoch
        | Denial::StaleInvariantGeneration { .. } => (Conflict, Retry(WithFreshAuthority)),
        Denial::OwnerUnavailable { .. } => (Unavailable, Retry(WithFreshAuthority)),
        Denial::Archived | Denial::Deleting => (Unavailable, Final),
        Denial::ForeignRuntime { .. }
        | Denial::OwnerMismatch
        | Denial::HomeProgramContractsRequired
        | Denial::HomeProgramIndexDefinitionsRequired
        | Denial::RecoveredCodecTransitionRequired => (Authorization, Reauthorize),
        Denial::ScopedCutoverDurabilityUnsupported
        | Denial::RetainedEntitySelectionDurabilityUnsupported => (InvalidInput, CorrectInput),
        Denial::UniqueFieldConflict(_) => (Conflict, CorrectInput),
        Denial::UniqueFieldIndexUnavailable { .. } => (Unavailable, Escalate),
        Denial::CanonicalArtifactEncoding(cause) => commit_encoding(cause),
        Denial::DurablePublicationRefused(cause) => durable_publication(cause),
        Denial::HomeProgramTransition(cause) => home_write(cause),
        Denial::CurrentReadDependency(cause) => publication_read_dependency(cause),
    }
}

pub(crate) fn publication_read_dependency(
    cause: &worth_relational::facade::mvcc::RelationalPublicationReadDependencyDenial,
) -> super::Posture {
    use worth_relational::facade::mvcc::RelationalPublicationReadDependencyDenial as Denial;
    match cause {
        Denial::NotCurrent | Denial::ConflictingSource => (Conflict, Retry(WithFreshAuthority)),
        Denial::CandidateUnavailable => (Unavailable, Final),
        Denial::EmptySourceUnsupported | Denial::AlreadyRequired => (InvalidInput, CorrectInput),
        Denial::ForeignOwner => (Authorization, Reauthorize),
    }
}

pub(crate) fn publication_deferred(
    cause: &worth_relational::facade::mvcc::RelationalPublicationDeferred,
) -> super::Posture {
    use worth_relational::facade::mvcc::{
        CompanionPreflightStop, RelationalPublicationDeferred as Denial,
    };
    match cause {
        Denial::CompanionPreflight(CompanionPreflightStop::Execution(request)) => {
            (request.denial_class(), request.disposition())
        }
        Denial::CompanionPreflight(
            CompanionPreflightStop::WorkCounterOverflow
            | CompanionPreflightStop::PreparationMemoryCounterOverflow,
        ) => (Exhausted, Final),
        Denial::CompanionPreflight(CompanionPreflightStop::ForeignCell)
        | Denial::CompanionRebindRequired => (Authorization, Reauthorize),
        Denial::CompanionPreflight(CompanionPreflightStop::SelectedPositionUnavailable {
            ..
        }) => (NotFound, Final),
        Denial::CompanionPreflight(
            CompanionPreflightStop::SelectedSourceMismatch
            | CompanionPreflightStop::RegistrationChanged
            | CompanionPreflightStop::ManagedSourceChanged,
        ) => (Conflict, Retry(WithFreshAuthority)),
        Denial::CompanionPreflight(CompanionPreflightStop::Interrupted(_)) => (Cancelled, Final),
        Denial::CompanionRegistrationPending
        | Denial::PatchPositionReservationContended
        | Denial::CompanionPreflight(
            CompanionPreflightStop::TopologyPending
            | CompanionPreflightStop::ManagedSourceNotPrepared,
        ) => (Conflict, Retry(AfterBackoff)),
        Denial::RetentionBackpressure
        | Denial::CandidateCapacityExhausted { .. }
        | Denial::PublishedSnapshotCapacityExhausted { .. } => (Exhausted, Retry(AfterBackoff)),
    }
}

pub(crate) fn result_snapshot_cleanup(
    cause: &branch::RelationalCommitResultSnapshotCleanupDenial,
) -> Cause<'_> {
    use branch::RelationalCommitResultSnapshotCleanupDenial as Denial;
    use branch::RelationalCommitResultSnapshotReleaseDenial as Release;
    match cause {
        Denial::NotOwner | Denial::OwnerBindingMismatch => ((Authorization, Reauthorize), None),
        Denial::Release(Release::Owner(owner)) => inherited(owner),
        Denial::Release(Release::RetirementInterrupted) => ((Cancelled, Final), None),
        Denial::Release(
            Release::Snapshot(_) | Release::ResultBindingMismatch | Release::RegistrationMismatch,
        ) => ((Invariant, Escalate), None),
    }
}

pub(crate) fn recovery_stop_posture(cause: &durability::RelationalRecoveryStop) -> super::Posture {
    use durability::RelationalRecoveryStop as Stop;
    let reportable: &dyn Reportable = match cause {
        Stop::Request(request) => request,
        Stop::Durability(error) => error,
        Stop::Content(denial) => denial,
        Stop::Allocation(allocation) => return execution::allocation_posture(allocation),
        Stop::AdmissionImage(_) => return (Invariant, Escalate),
    };
    (reportable.denial_class(), reportable.disposition())
}

fn home_write(cause: &durability::RelationalHomeProgramWriteDenial) -> super::Posture {
    use durability::RelationalHomeProgramWriteDenial as Denial;
    match cause {
        Denial::TransitionRequired => (Authorization, Reauthorize),
        Denial::Admission(cause) => super::home_transition_admission(cause),
        Denial::BodyMismatch | Denial::UnsupportedBody | Denial::TransitionNotRequested => {
            (InvalidInput, CorrectInput)
        }
        Denial::BodyCapacityOverflow => (Exhausted, Final),
        Denial::BodyEncoding => (Defect, Escalate),
        Denial::TransitionAlreadyBound => (Conflict, Reauthorize),
        Denial::MediumMoved => (Unavailable, Final),
    }
}

fn commit_encoding(
    cause: &durability::RelationalCanonicalCommitArtifactEncodeDenial,
) -> super::Posture {
    use durability::RelationalCanonicalCommitArtifactEncodeDenial as Denial;
    match cause {
        Denial::Request(request) => (request.denial_class(), request.disposition()),
        Denial::Allocation(allocation) => execution::allocation_posture(allocation),
        Denial::Readmission(stop) => recovery_stop_posture(stop),
        Denial::StorageUnavailable(_) => (Unavailable, Escalate),
        Denial::FrameSizeOverflow | Denial::SizeLimit { .. } => (Exhausted, CorrectInput),
        Denial::Frame(_)
        | Denial::PayloadEncoding { .. }
        | Denial::CountEmissionMismatch { .. } => (Defect, Escalate),
        // Future encoding denials retain the original typed source.
        _ => (Defect, Escalate),
    }
}

fn transition_encoding(
    cause: &durability::RelationalBranchTransitionArtifactEncodeDenial,
) -> super::Posture {
    use durability::RelationalBranchTransitionArtifactEncodeDenial as Denial;
    match cause {
        Denial::Allocation(allocation) => execution::allocation_posture(allocation),
        Denial::FrameSizeOverflow => (Exhausted, CorrectInput),
        Denial::PayloadEncoding { .. } | Denial::CountEmissionMismatch { .. } => (Defect, Escalate),
        // Future encoding denials retain the original typed source.
        _ => (Defect, Escalate),
    }
}

fn durable_publication(cause: &durability::RelationalDurablePublicationRefusal) -> super::Posture {
    use durability::RelationalDurablePublicationRefusal as Denial;
    match cause {
        Denial::HomeProgramTransition(cause) => home_write(cause),
        Denial::Encoding(cause) => commit_encoding(cause),
        Denial::TransitionEncoding(cause) => transition_encoding(cause),
        Denial::MediumMoved => (Unavailable, Final),
        Denial::ProvenNoEffect(failure) => (failure.denial_class(), failure.disposition()),
        _ => (Defect, Escalate),
    }
}
