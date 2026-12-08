use super::{
    denial_cause::DenialCause, WorthQueryApplicationCommitDenial,
    WorthQueryApplicationCommitDenialKind,
};
use worth_execution::report::{
    Disposition::{CorrectInput, Escalate, Retry},
    RetryHint::{AfterBackoff, AfterBasisAdvance},
};
use worth_query_admission::integration::denial_report::DenialDescription;

worth_query_admission::query_denial_report!(
    WorthQueryApplicationCommitDenialKind,
    "query.commit", "The application commit was refused.",
    match {
        Self::Content(cause) => (from cause),
        Self::WorkflowSettlementDenied { kind: cause } | Self::SigningLifecycleObservation { kind: cause } => (from cause),
        Self::ExecutionResource { denial: cause, .. } => (from cause),
        Self::SignedCreationAuthentication { kind: cause } => (from cause),
        Self::IdempotencyPreparationBusy => (Unavailable, Retry(AfterBackoff)),
        Self::StaleIncarnation | Self::ProductBasisStale | Self::ProgramNotActiveOnOccurrence { .. } => (Conflict, Retry(AfterBasisAdvance)),
        Self::UniqueValueTaken | Self::IdempotencyIntentDrift | Self::ExpectedHeadMoved => (Conflict, CorrectInput),
        Self::OriginalEffectReleased => (Conflict),
        Self::ContentInconsistency | Self::ProviderRejected | Self::UnobservedWrite
        | Self::ExecutionWorkerPanicked { .. } | Self::ExecutionUncheckedCustomKernel { .. }
        | Self::ExecutionIdentitiesNotCanonical { .. } | Self::CoupledRefusalWithoutSubject => (Defect),
        Self::StorageUnavailable(cause) => (Unavailable; cause),
        Self::ExecutionNestedPatternStopped { .. } | Self::UniqueIndexUnavailable
        | Self::StagedBlobUnavailable | Self::SigningLifecycleUnavailable | Self::ProgramSupportRetired | Self::ProgramActivationUnresolved => (Unavailable),
        Self::ActiveSnapshotCapacityExhausted { .. } | Self::RetentionCapacityExhausted
        | Self::RetentionIdentityExhausted | Self::SnapshotIdentityExhausted
        | Self::CandidateIdentityExhausted | Self::IndexMaintenanceBudgetExceeded
        | Self::IndexGenerationIdentityExhausted | Self::SigningLifecycleEvidenceCapacity { .. }
        | Self::SigningLifecycleSubjectCapacity { .. } | Self::SigningLifecycleRepresentationCapacity => (Exhausted),
        Self::CustomInvariantDenied | Self::DomainValueRejected | Self::SignedEntityImmutable => (Invariant),
        Self::IdempotencyIntentUnverifiable => (Indeterminate, Escalate),
        Self::IdempotencyForeignAffinity | Self::SigningLifecycleForgery | Self::WorkflowAuthorityRequired => (Authorization),
        _ => (InvalidInput),
    }
);

worth_query_admission::query_denial_report!(WorthQueryApplicationCommitDenial, denial => {
    if let Some(cause) = denial.authorization_denial_kind() {
        return DenialDescription::forward(&cause);
    }
    if let Some(cause) = denial.execution_denial_cause() {
        return match &cause {
            Ok(cause) => DenialDescription::forward(cause),
            Err(cause) => DenialDescription::forward(cause),
        };
    }
    if let Some(cause) = denial.allocation_denial() {
        return DenialDescription::forward(cause);
    }
    match denial.cause.as_deref() {
        Some(DenialCause::CoupledProducer(cause)) => DenialDescription::forward(cause),
        Some(DenialCause::SigningLifecycleAttempt(cause)) => DenialDescription::forward(cause),
        _ => DenialDescription::forward(&denial.kind),
    }
}; denial => {
    match denial.cause.as_deref() {
        Some(DenialCause::Execution(Ok(cause))) => Some(cause),
        Some(DenialCause::Execution(Err(cause))) => Some(cause),
        Some(DenialCause::ProviderSession(cause)) => Some(cause),
        Some(DenialCause::CoupledProducer(cause)) => Some(cause),
        Some(DenialCause::SigningLifecycleAttempt(cause)) => Some(cause),
        _ => Some(&denial.kind),
    }
});
