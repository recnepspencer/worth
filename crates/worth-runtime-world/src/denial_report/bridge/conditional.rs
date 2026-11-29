//! Classify the typed kind exposed by Bridge's conditional refusal.

use crate::denial_report::{signal, Posture};
use worth_execution::report::{DenialClass::*, Disposition::*, Reportable, RetryHint::*};
use worth_runtime_bridge::facade::{
    BridgeConditionalDenial, BridgeConditionalDenialKind, BridgeManagedTemporalDenialKind,
    BridgeSignalDenial, BridgeSnapshotReadError, BridgeSnapshotReadErrorKind,
};

pub(super) fn posture(cause: &BridgeConditionalDenial) -> Posture {
    use BridgeConditionalDenialKind as Kind;
    // Bridge exposes an owned clone of the kind. It supplies classification,
    // while a source must borrow an error that lives inside the original.
    match cause.kind() {
        Kind::ExecutionDenied(denial) => (denial.denial_class(), denial.disposition()),
        Kind::Delivery(error) => (error.denial_class(), error.disposition()),
        Kind::SnapshotRead(error) => snapshot_read(&error),
        Kind::SignalExecution(denial) => signal_posture(&denial),
        Kind::ManagedClockAdmission(denial) => clock_posture(denial),
        Kind::ConditionalRetentionCapacity => (Exhausted, Retry(AfterBackoff)),
        Kind::ConditionalTargetReferenceExhausted => (Exhausted, Final),
        Kind::ConditionalRetentionClosed => (Unavailable, Final),
        Kind::ConditionalRetentionQuarantined | Kind::ManagedClockQuarantined => (Defect, Escalate),
        Kind::StaleLowering => (Conflict, Retry(WithFreshAuthority)),
        Kind::SignalNodeAlreadyBound => (Conflict, Final),
        Kind::ForeignSignalGraph
        | Kind::OperationAuthorityMismatch
        | Kind::GraphAuthorityMismatch
        | Kind::CorrespondenceAdmission => (Authorization, Reauthorize),
        Kind::MissingSourceObservation | Kind::ConditionalTransitionMissing => (NotFound, Final),
        Kind::SnapshotAdmission => (Unavailable, Final),
        Kind::EmptyCorrespondenceSet
        | Kind::MixedSignalNodes
        | Kind::DeclarationLocationMismatch
        | Kind::DeclarationCorrespondenceMismatch
        | Kind::MissingConditionProvider
        | Kind::ExtraConditionProvider
        | Kind::MissingDependencyComparator
        | Kind::ExtraDependencyComparator
        | Kind::MissingOutputComparator
        | Kind::ExtraOutputComparator
        | Kind::MissingReuseComparator
        | Kind::ExtraReuseComparator
        | Kind::MissingTriggerProvider
        | Kind::ExtraTriggerProvider
        | Kind::MissingWakeProvider
        | Kind::ExtraWakeProvider
        | Kind::MissingComputeProvider
        | Kind::ExtraComputeProvider
        | Kind::UnsupportedMaintenancePosture
        | Kind::UnsupportedArtifactPosture
        | Kind::SignalContractInstallation => (InvalidInput, CorrectInput),
        Kind::SignalContractMismatch
        | Kind::DependencyOrdinalMismatch
        | Kind::SnapshotMismatch
        | Kind::SourcePostureMismatch
        | Kind::AttemptMismatch
        | Kind::ManagedWakeMismatch => (Invariant, Escalate),
    }
}

fn snapshot_read(error: &BridgeSnapshotReadError) -> Posture {
    use worth_relational::facade::change_source::RelationalObservationReadDenial as Read;
    use BridgeSnapshotReadErrorKind as Kind;
    match error.kind() {
        Kind::ExecutionDenied(denial) => (denial.denial_class(), denial.disposition()),
        Kind::ObservationRead(Read::Execution(denial)) => {
            (denial.denial_class(), denial.disposition())
        }
        Kind::ObservationRead(Read::ForeignObservation) => (Authorization, Reauthorize),
        Kind::ExternalSnapshotReadFailure => (ExternalEffect, Escalate),
        Kind::ProjectionMaskRejected | Kind::AspectContractValidationDenied => {
            (InvalidInput, CorrectInput)
        }
        Kind::SnapshotIdentityMismatch
        | Kind::DuplicateRecord
        | Kind::RecordCountMismatch
        | Kind::MissingRecord
        | Kind::ExtraRecord => (Invariant, Escalate),
    }
}

fn clock_posture(kind: BridgeManagedTemporalDenialKind) -> Posture {
    use BridgeManagedTemporalDenialKind as Kind;
    match kind {
        Kind::InvalidContract => (InvalidInput, CorrectInput),
        Kind::DuplicateClockBinding => (Conflict, Final),
        Kind::ForeignClockBinding | Kind::ForeignClockSource | Kind::ForeignClockTimeline => {
            (Authorization, Reauthorize)
        }
        Kind::ClosedClockBinding => (Unavailable, Final),
        Kind::IntentCapacityExhausted | Kind::RetentionCapacityExhausted => (Exhausted, Final),
        Kind::RetentionQuarantined | Kind::LaneQuarantined => (Defect, Escalate),
        Kind::IntentRevisionConflict => (Conflict, Retry(WithFreshAuthority)),
        Kind::SignalTemporalFailure => (ExternalEffect, Escalate),
    }
}

fn signal_posture(cause: &BridgeSignalDenial) -> Posture {
    use worth_signal::facade::branch::{
        SignalConditionalEvaluationReadmissionDenial as Evaluation,
        SignalConditionalInstallationChangeDenial as Change,
        SignalConditionalServiceIssuanceDenial as Issuance,
        SignalOwnerServiceIssuanceDenial as Owner,
    };
    use BridgeSignalDenial as Denial;
    match cause {
        Denial::ContractInstallation(denial) => signal::conditional_contract(denial),
        Denial::InstallationExtension(denial) => signal::conditional_installation(denial).0,
        Denial::Error(error) => (error.denial_class(), error.disposition()),
        Denial::BranchObservation(denial) => signal::basis_observation(denial).0,
        Denial::BranchReadmission(denial) => signal::basis_readmission(denial).0,
        Denial::ConditionalExecution(denial) => signal::conditional_service(denial).0,
        Denial::UnsealedOwnerServices | Denial::MissingConditionalPort => (Unavailable, Final),
        Denial::DefinitionPublicationAlreadyOwned => (Conflict, Final),
        Denial::OwnerServiceIssuance(
            Owner::LiveBranchCapacityExhausted { .. }
            | Owner::RetirementReceiptCapacityExhausted { .. },
        ) => (Exhausted, Final),
        Denial::OwnerServiceIssuance(Owner::ConditionalRetentionBudgetMismatch) => {
            (InvalidInput, CorrectInput)
        }
        Denial::OwnerServiceIssuance(
            Owner::EventSubscriberStateConfigured
            | Owner::ObservationRegistrationStateConfigured
            | Owner::ManagedQueueStateConfigured { .. }
            | Owner::DefinitionPublicationAlreadyIssued,
        ) => (Conflict, Final),
        Denial::ConditionalServiceIssuance(Issuance::OwnerUnavailable(_))
        | Denial::InstallationChange(Change::OwnerUnavailable(_))
        | Denial::EvaluationReadmission(Evaluation::OwnerUnavailable(_)) => {
            (Unavailable, Retry(WithFreshAuthority))
        }
        Denial::ConditionalServiceIssuance(Issuance::OwnerAdmission(denial))
        | Denial::InstallationChange(Change::OwnerAdmission(denial))
        | Denial::EvaluationReadmission(Evaluation::OwnerAdmission(denial)) => {
            signal::basis_observation(denial).0
        }
        Denial::ConditionalServiceIssuance(
            Issuance::StaleBasisAdmission | Issuance::BasisMismatch { .. },
        )
        | Denial::InstallationChange(Change::StaleBasisAdmission)
        | Denial::EvaluationReadmission(Evaluation::StaleBasisAdmission) => {
            (Conflict, Retry(WithFreshAuthority))
        }
        Denial::ConditionalServiceIssuance(Issuance::DefinitionReadmissionRequired)
        | Denial::InstallationChange(Change::DefinitionReadmissionRequired)
        | Denial::EvaluationReadmission(Evaluation::DefinitionReadmissionRequired) => {
            (Indeterminate, Escalate)
        }
        Denial::ConditionalServiceIssuance(Issuance::ForeignBasis | Issuance::ClaimantMismatch) => {
            (Authorization, Reauthorize)
        }
        Denial::ConditionalServiceIssuance(
            Issuance::CaptureCapacityExhausted | Issuance::CaptureWorkExhausted { .. },
        )
        | Denial::InstallationChange(
            Change::SuccessorCaptureCapacityExhausted
            | Change::SuccessorCaptureWorkExhausted { .. },
        )
        | Denial::EvaluationReadmission(
            Evaluation::EvaluationIdentityExhausted | Evaluation::AdmissionCapacityExhausted,
        ) => (Exhausted, Final),
        Denial::ConditionalServiceIssuance(Issuance::CaptureUnavailable)
        | Denial::InstallationChange(Change::SuccessorCaptureUnavailable)
        | Denial::EvaluationReadmission(Evaluation::AdmissionUnavailable) => (Unavailable, Final),
        Denial::InstallationChange(Change::DefinitionMismatch)
        | Denial::EvaluationReadmission(
            Evaluation::DefinitionMismatch
            | Evaluation::TransitionChainIncomplete
            | Evaluation::TransitionChainMismatch,
        ) => (Invariant, Escalate),
        Denial::EvaluationReadmission(Evaluation::PredecessorNotExecuted) => (Conflict, Final),
        Denial::EvaluationReadmission(Evaluation::SlotBusy) => (Conflict, Retry(AfterBackoff)),
        Denial::EvaluationReadmission(Evaluation::SlotPoisoned | Evaluation::UnconsumedUnwind) => {
            (Defect, Escalate)
        }
        Denial::InstallationChange(Change::SignalMutation(error))
        | Denial::EvaluationReadmission(Evaluation::SlotAdmission(error)) => {
            (error.denial_class(), error.disposition())
        }
    }
}
