use super::super::{
    WorthQueryTemporalReentryOutcome as Outcome, WorthQueryTemporalTerminalFailure as Terminal,
};
use crate::domain_computation::primary_graph::{
    WorthQueryApplicationCommitDenial as Denial, WorthQueryApplicationCommitDenialKind as Kind,
    WorthQueryManagedComputationResourceDenial as Resource, WorthQueryMemoryLimitLevel as Level,
};
use crate::domain_computation::{
    WorthQueryProviderSessionControlStopKind as Control,
    WorthQueryProviderSessionDenialKind as Session,
};
use worth_query_execution_contracts::facade::WorthQueryApplicationCommitDenialStage as Stage;

pub fn classify_denial(denial: &Denial) -> Outcome {
    if let Some(invariant) = denial.custom_invariant_denial() {
        return Outcome::TerminalFailure(Terminal::CustomInvariant(invariant.clone()));
    }
    if denial.stage() == Stage::ProviderCommit {
        let outcome = classify_kind(denial.kind());
        if matches!(&outcome, Outcome::RetryableCommitFailure(_)) {
            return outcome;
        }
    }
    if let Some(cause) = denial.execution_denial_cause() {
        return match (denial.stage(), cause) {
            (Stage::ProviderCommit, Err(Control::Cancelled)) => {
                Outcome::RetryableExecutionControlStopped(Control::Cancelled)
            }
            (Stage::ProviderCommit, Err(Control::TimedOut)) => {
                Outcome::RetryableExecutionControlStopped(Control::TimedOut)
            }
            (
                stage @ (Stage::ProposalBinding
                | Stage::BridgePlanning
                | Stage::BasisAdmission
                | Stage::ResourceAdmission
                | Stage::ManagedRunAdmission
                | Stage::ProviderPlan
                | Stage::Idempotency
                | Stage::DecisionReadSet
                | Stage::EffectLowering
                | Stage::ElevationTransition
                | Stage::DelegationTransition
                | Stage::ProvisionalState
                | Stage::InvariantExecution),
                Err(kind @ (Control::Cancelled | Control::TimedOut)),
            ) => Outcome::TerminalFailure(Terminal::ApplicationExecution {
                stage,
                cause: Err(kind),
            }),
            (
                stage @ (Stage::ProposalBinding
                | Stage::BridgePlanning
                | Stage::BasisAdmission
                | Stage::ResourceAdmission
                | Stage::ManagedRunAdmission
                | Stage::ProviderPlan
                | Stage::Idempotency
                | Stage::DecisionReadSet
                | Stage::EffectLowering
                | Stage::ElevationTransition
                | Stage::DelegationTransition
                | Stage::ProvisionalState
                | Stage::InvariantExecution
                | Stage::ProviderCommit),
                Ok(
                    kind @ (Session::ExecutionResource {
                        denial:
                            Resource::MemoryLimit {
                                level:
                                    Level::Policy
                                    | Level::PolicyAncestor(_)
                                    | Level::Process
                                    | Level::Declared,
                                ..
                            }
                            | Resource::WorkExhausted
                            | Resource::WorkCounterOverflow
                            | Resource::AccountingUnavailable
                            | Resource::RetainedBytesExhausted
                            | Resource::ScratchCapacityExceeded
                            | Resource::ResultCapacityExceeded
                            | Resource::CapacityOverflow
                            | Resource::NativeAllocationRefused { .. }
                            | Resource::ChargedBytesOverflow
                            | Resource::WorkerLimit
                            | Resource::PolicyMemoryLimit
                            | Resource::WorkLimit
                            | Resource::NestedLeaseMisuse
                            | Resource::NestedAdvancementOpening
                            | Resource::ForeignAdmissionClock
                            | Resource::ForeignAdvancementPhase
                            | Resource::NoActiveExecutionScope
                            | Resource::EquivalenceContractUnavailable,
                        ..
                    }
                    | Session::ProjectionContract { .. }
                    | Session::HistoricalVisibility { .. }
                    | Session::OutputCorrespondenceMismatch { .. }
                    | Session::ContentInconsistency
                    | Session::Content(_)
                    | Session::StorageUnavailable(_)
                    | Session::ForeignOperationAttempt
                    | Session::ForeignExecutionBasis
                    | Session::ForeignGraphAuthority
                    | Session::StaleIncarnation
                    | Session::UndeclaredOperationScope
                    | Session::ResourceEnvelopeMismatch
                    | Session::ExecutionNestedPatternStopped { .. }
                    | Session::ExecutionWorkerPanicked { .. }
                    | Session::ExecutionIdentitiesNotCanonical { .. }
                    | Session::ExecutionUncheckedCustomKernel { .. }
                    | Session::ActiveSnapshotCapacityExhausted { .. }
                    | Session::AllocationDenied
                    | Session::RetentionCapacityExhausted
                    | Session::RetentionIdentityExhausted
                    | Session::SnapshotIdentityExhausted
                    | Session::CandidateIdentityExhausted
                    | Session::IndexMaintenanceBudgetExceeded
                    | Session::IndexGenerationIdentityExhausted
                    | Session::ReachabilityCapacityExceeded
                    | Session::ProviderIdentityMismatch
                    | Session::SessionProtocolUnsupported
                    | Session::ProviderRejected
                    | Session::RelationalPreEffect(_)
                    | Session::ProviderPanicked
                    | Session::TokenNotMintedForPlan
                    | Session::EmptyPhysicalSessionIdentity
                    | Session::SessionIdentityExhausted),
                ),
            ) => Outcome::TerminalFailure(Terminal::ApplicationExecution {
                stage,
                cause: Ok(kind),
            }),
        };
    }
    classify_kind(denial.kind())
}

pub fn classify_kind(kind: Kind) -> Outcome {
    match kind {
        Kind::IdempotencyPreparationBusy => Outcome::RetryableCommitFailure(kind),
        Kind::ContentInconsistency | Kind::Content(_) | Kind::StorageUnavailable(_) => {
            Outcome::TerminalFailure(Terminal::ApplicationCommit(kind))
        }
        Kind::ActiveSnapshotCapacityExhausted {
            maximum_active_snapshots,
        } => Outcome::SnapshotCapacityBackpressured {
            maximum_active_snapshots,
        },
        Kind::RetentionCapacityExhausted => Outcome::RetentionCapacityBackpressured,
        // Preparation execution failures remain retryable with their exact cause.
        Kind::ExecutionWorkerPanicked { .. }
        | Kind::ExecutionNestedPatternStopped { .. }
        | Kind::ExecutionUncheckedCustomKernel { .. }
        | Kind::ExecutionIdentitiesNotCanonical { .. } => Outcome::RetryableCommitFailure(kind),
        Kind::ExecutionResource { denial, .. } => match denial {
            Resource::MemoryLimit {
                level: Level::Process | Level::Policy | Level::PolicyAncestor(_) | Level::Declared,
                ..
            }
            | Resource::WorkExhausted
            | Resource::ResultCapacityExceeded
            | Resource::WorkCounterOverflow
            | Resource::ChargedBytesOverflow
            | Resource::CapacityOverflow
            | Resource::NativeAllocationRefused { .. }
            | Resource::NestedLeaseMisuse
            | Resource::NoActiveExecutionScope
            | Resource::ScratchCapacityExceeded => Outcome::RetryableCommitFailure(kind),
            Resource::AccountingUnavailable => {
                Outcome::TerminalFailure(Terminal::ApplicationCommit(kind))
            }
            // Opening another request on the same thread is a caller defect.
            Resource::NestedAdvancementOpening => {
                Outcome::TerminalFailure(Terminal::ApplicationCommit(kind))
            }
            // A phase from another installed runtime is a caller defect, never pressure.
            Resource::ForeignAdvancementPhase | Resource::ForeignAdmissionClock => {
                Outcome::TerminalFailure(Terminal::ApplicationCommit(kind))
            }
            // Unreachable at HEAD: Relational's remaining-work child retains the
            // parent's workers, memory and determinism and lowers its work limit.
            Resource::WorkerLimit
            | Resource::PolicyMemoryLimit
            | Resource::WorkLimit
            | Resource::EquivalenceContractUnavailable => {
                Outcome::TerminalFailure(Terminal::ApplicationCommit(kind))
            }
            // Retained state is not a Relational execution cause; scratch is.
            Resource::RetainedBytesExhausted => {
                Outcome::TerminalFailure(Terminal::ApplicationCommit(kind))
            }
        },
        Kind::UnobservedWrite
        | Kind::ProviderRejected
        | Kind::CustomInvariantDenied
        | Kind::DomainValueRejected
        | Kind::WorkflowSettlementDenied { .. }
        | Kind::ProductBasisStale
        | Kind::UniqueValueTaken
        | Kind::UniqueIndexUnavailable
        | Kind::RetentionIdentityExhausted
        | Kind::SnapshotIdentityExhausted
        | Kind::CandidateIdentityExhausted
        | Kind::IndexMaintenanceBudgetExceeded
        | Kind::IndexGenerationIdentityExhausted
        | Kind::ReachabilityCapacityExceeded
        | Kind::IdempotencyForeignAffinity
        | Kind::IdempotencyIntentDrift
        | Kind::OriginalEffectReleased
        | Kind::IdempotencyIntentUnverifiable
        | Kind::MutationBindingMismatch
        | Kind::MutationInputMismatch
        | Kind::OperationBodyExecutionRequired
        | Kind::CoupledRefusalWithoutSubject
        | Kind::SignedCreationAuthentication { .. }
        | Kind::SignedEntityImmutable
        | Kind::SigningLifecycleForgery
        | Kind::SigningLifecycleUnavailable
        | Kind::SigningLifecycleEvidenceCapacity { .. }
        | Kind::SigningLifecycleSubjectCapacity { .. }
        | Kind::SigningLifecycleRepresentationCapacity
        | Kind::SigningLifecycleObservation { .. }
        | Kind::ElevationTransitionRequired
        | Kind::ElevationRequestProgramMismatch
        | Kind::ElevationApprovalProgramMismatch
        | Kind::ElevationCloseProgramMismatch
        | Kind::MandatoryReviewProgramMismatch
        | Kind::DelegationActivationRequired
        | Kind::CapabilityRevocationRequired
        | Kind::RequiredOutputPreparationMissing
        | Kind::ApplicationProgramRequired
        | Kind::WorkflowAuthorityRequired
        | Kind::ProgramNotActiveOnOccurrence { .. }
        | Kind::ProgramSupportRetired
        | Kind::ProgramActivationUnresolved
        | Kind::StaleIncarnation
        | Kind::CorrectionContextMismatch
        | Kind::CorrectionIdentityMismatch => {
            Outcome::TerminalFailure(Terminal::ApplicationCommit(kind))
        }
    }
}
