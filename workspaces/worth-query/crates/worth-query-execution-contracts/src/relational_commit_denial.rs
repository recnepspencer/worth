//! Routes Relational commit stops while borrowing the original owner evidence.

use crate::provider_session_denial_kind::{
    WorthQueryProviderSessionControlStopKind as Control,
    WorthQueryProviderSessionDenialKind as Kind,
};
use crate::relational_execution_denial::{relational_execution_kind, relational_execution_report};
use worth_relational::facade::{
    branch::RelationalBranchBasisDenial,
    mvcc::{
        CompanionPreflightStop, RelationalInterruptionEvent, RelationalOperationInterruption,
        RelationalPublicationDeferred, RelationalPublicationFailureKind,
    },
    transactions::{
        CommitExecutionDenial, CommitExecutionDenialKind, InvariantViolationFields,
        TransactionCommitError,
    },
};

#[derive(Debug)]
pub enum RelationalCommitStop {
    Execution(CommitExecutionDenial),
    Interrupted(RelationalInterruptionEvent),
    Deferred(RelationalPublicationDeferred),
    PreEffect(Kind),
    RecoveryRequired,
}

pub fn classify_relational_commit(error: &TransactionCommitError) -> RelationalCommitStop {
    use RelationalCommitStop as Stop;
    use TransactionCommitError as Error;
    match error {
        Error::Execution { denial, .. } => Stop::Execution(*denial),
        Error::Interrupted { interruption, .. } => Stop::Interrupted(*interruption),
        Error::PublicationDeferred { deferred, .. } => Stop::Deferred(*deferred),
        Error::PublicationFailed { failure, .. } => Stop::PreEffect(match failure.kind() {
            RelationalPublicationFailureKind::SnapshotIdentityExhausted => {
                Kind::SnapshotIdentityExhausted
            }
            RelationalPublicationFailureKind::CandidateIdentityExhausted => {
                Kind::CandidateIdentityExhausted
            }
            RelationalPublicationFailureKind::RetentionIdentityExhausted => {
                Kind::RetentionIdentityExhausted
            }
            RelationalPublicationFailureKind::OutputAdoptionRequired { .. } => {
                Kind::RelationalPreEffect(RelationalPreEffectDenial::OutputAdoptionRequired)
            }
            RelationalPublicationFailureKind::PatchPositionCapacityExhausted => {
                Kind::RelationalPreEffect(RelationalPreEffectDenial::PatchPositionCapacityExhausted)
            }
            RelationalPublicationFailureKind::PreparedBasisDescriptor(cause)
            | RelationalPublicationFailureKind::NextBasisAdmission(cause)
            | RelationalPublicationFailureKind::BranchObservation(cause) => {
                relational_branch_basis_kind(cause)
            }
            RelationalPublicationFailureKind::SelectedRootUnavailable => {
                Kind::RelationalPreEffect(RelationalPreEffectDenial::BranchBasisUnavailable)
            }
            RelationalPublicationFailureKind::SnapshotCountOverflow
            | RelationalPublicationFailureKind::PreparedRootMismatch
            | RelationalPublicationFailureKind::RetentionOwner
            | RelationalPublicationFailureKind::PendingSettlementIdentityConflict => {
                Kind::RelationalPreEffect(RelationalPreEffectDenial::PublicationFailed)
            }
        }),
        Error::DurabilityUnresolved { .. } => Stop::RecoveryRequired,
        Error::Conflict { .. } => Stop::PreEffect(Kind::RelationalPreEffect(
            RelationalPreEffectDenial::CommitConflict,
        )),
        Error::Preparation { .. } => Stop::PreEffect(Kind::RelationalPreEffect(
            RelationalPreEffectDenial::CommitPreparationRejected,
        )),
        Error::Publication { .. } | Error::PublicationDenied { .. } => Stop::PreEffect(
            Kind::RelationalPreEffect(RelationalPreEffectDenial::PublicationRejected),
        ),
    }
}

pub fn commit_execution_kind(denial: CommitExecutionDenial) -> Result<Kind, Control> {
    let CommitExecutionDenialKind::Cause(cause) = denial.kind;
    relational_execution_kind(cause, denial.partition_identity)
}

pub fn relational_branch_basis_kind(denial: &RelationalBranchBasisDenial) -> Kind {
    match denial {
        RelationalBranchBasisDenial::RetentionCapacityExhausted => Kind::RetentionCapacityExhausted,
        RelationalBranchBasisDenial::RetentionIdentityExhausted => Kind::RetentionIdentityExhausted,
        RelationalBranchBasisDenial::SnapshotIdentityExhausted => Kind::SnapshotIdentityExhausted,
        RelationalBranchBasisDenial::Cancelled => {
            Kind::RelationalPreEffect(RelationalPreEffectDenial::BranchBasisCancelled)
        }
        RelationalBranchBasisDenial::TimedOut => {
            Kind::RelationalPreEffect(RelationalPreEffectDenial::BranchBasisTimedOut)
        }
        RelationalBranchBasisDenial::UnknownBranch(_)
        | RelationalBranchBasisDenial::ArchivedBranch(_)
        | RelationalBranchBasisDenial::DeletingBranch(_)
        | RelationalBranchBasisDenial::MaterializationUnavailable
        | RelationalBranchBasisDenial::UnavailableRetainedTarget
        | RelationalBranchBasisDenial::OwnerUnavailable
        | RelationalBranchBasisDenial::OwnerFailure => {
            Kind::RelationalPreEffect(RelationalPreEffectDenial::BranchBasisUnavailable)
        }
        RelationalBranchBasisDenial::StaleReferenceGeneration
        | RelationalBranchBasisDenial::WrongBranchLocalTruthVersion => {
            Kind::RelationalPreEffect(RelationalPreEffectDenial::BranchBasisStale)
        }
        RelationalBranchBasisDenial::MalformedDescriptor
        | RelationalBranchBasisDenial::UnsupportedDescriptorVersion { .. }
        | RelationalBranchBasisDenial::ForeignRuntime { .. }
        | RelationalBranchBasisDenial::EmptyCommittedTargetMismatch
        | RelationalBranchBasisDenial::WrongImmutableTarget
        | RelationalBranchBasisDenial::MixedAxis(_) => {
            Kind::RelationalPreEffect(RelationalPreEffectDenial::BranchBasisRejected)
        }
    }
}

pub fn is_relation_law(fields: &InvariantViolationFields) -> bool {
    matches!(
        fields,
        InvariantViolationFields::RelationCardinalityEndpoint { .. }
            | InvariantViolationFields::RelationEndpointDeletionIntegrity { .. }
            | InvariantViolationFields::RelationEndpointKindSelfEdge { .. }
            | InvariantViolationFields::ConnectivityMinimum { .. }
            | InvariantViolationFields::PartitionIsolation { .. }
            | InvariantViolationFields::RelationSymmetry { .. }
            | InvariantViolationFields::RelationUniqueness { .. }
            | InvariantViolationFields::Acyclicity { .. }
    )
}

worth_query_admission::query_denial_report!(RelationalCommitStop, denial => {
    use worth_query_admission::query_denial_description as description;
    match denial {
        Self::Execution(denial) => {
            let CommitExecutionDenialKind::Cause(cause) = denial.kind;
            relational_execution_report(
                cause,
                description!(@code "query.contracts.relational_commit.execution"),
                "Relational execution stopped during commit.",
            )
        },
        Self::Interrupted(cause) => description!(
            "query.contracts.relational_commit.interrupted",
            from &relational_control_stop(cause),
            "Request control stopped the Relational commit.",
        ),
        Self::Deferred(cause) => publication_deferred_report(cause),
        Self::PreEffect(cause) => cause.report_description(),
        Self::RecoveryRequired => description!(
            "query.contracts.relational_commit.recovery_required",
            Indeterminate,
            "Relational commit: recovery required.",
        ),
    }
});

impl std::error::Error for RelationalCommitStop {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::PreEffect(cause) => Some(cause),
            Self::Execution(cause) => {
                let CommitExecutionDenialKind::Cause(cause) = &cause.kind;
                Some(cause)
            }
            Self::Deferred(RelationalPublicationDeferred::CompanionPreflight(
                CompanionPreflightStop::Execution(cause),
            )) => Some(cause),
            Self::Interrupted(_) | Self::Deferred(_) | Self::RecoveryRequired => None,
        }
    }
}

fn relational_control_stop(event: &RelationalInterruptionEvent) -> Control {
    match event.interruption() {
        RelationalOperationInterruption::Cancelled => Control::Cancelled,
        RelationalOperationInterruption::TimedOut => Control::TimedOut,
    }
}

fn publication_deferred_report(
    deferred: &RelationalPublicationDeferred,
) -> worth_query_admission::integration::denial_report::DenialDescription {
    use worth_query_admission::integration::denial_report::{
        report::{DenialClass, Disposition, RetryHint},
        DenialDescription,
    };
    use worth_query_admission::query_denial_description as describe;
    use RelationalPublicationDeferred as Deferred;

    let code = describe!(@code "query.contracts.relational_commit.deferred");
    let summary = "Relational commit was deferred.";
    let (class, disposition) = match deferred {
        Deferred::CompanionPreflight(CompanionPreflightStop::Execution(cause)) => {
            return relational_execution_report(*cause, code, summary);
        }
        Deferred::CompanionPreflight(CompanionPreflightStop::Interrupted(event)) => {
            return DenialDescription::from_cause(code, summary, &relational_control_stop(event));
        }
        Deferred::PatchPositionReservationContended => (
            DenialClass::Conflict,
            Disposition::Retry(RetryHint::AfterBackoff),
        ),
        Deferred::CompanionRegistrationPending
        | Deferred::CompanionPreflight(
            CompanionPreflightStop::TopologyPending
            | CompanionPreflightStop::ManagedSourceNotPrepared
            | CompanionPreflightStop::SelectedPositionUnavailable { .. },
        ) => (DenialClass::Unavailable, Disposition::Final),
        Deferred::CompanionRebindRequired
        | Deferred::CompanionPreflight(
            CompanionPreflightStop::SelectedSourceMismatch
            | CompanionPreflightStop::ForeignCell
            | CompanionPreflightStop::RegistrationChanged
            | CompanionPreflightStop::ManagedSourceChanged,
        ) => (DenialClass::Conflict, Disposition::Final),
        Deferred::RetentionBackpressure
        | Deferred::CandidateCapacityExhausted { .. }
        | Deferred::PublishedSnapshotCapacityExhausted { .. }
        | Deferred::CompanionPreflight(
            CompanionPreflightStop::WorkCounterOverflow
            | CompanionPreflightStop::PreparationMemoryCounterOverflow,
        ) => (DenialClass::Exhausted, Disposition::Final),
    };
    DenialDescription::new(code, class, summary).with_disposition(disposition)
}

/// Relational pre-effect classifications not represented by a Query resource stop.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RelationalPreEffectDenial {
    CommitConflict,
    CommitPreparationRejected,
    PublicationRejected,
    PublicationFailed,
    BranchBasisRejected,
    BranchBasisUnavailable,
    BranchBasisStale,
    OutputAdoptionRequired,
    PatchPositionCapacityExhausted,
    BranchBasisCancelled,
    BranchBasisTimedOut,
}

worth_query_admission::query_denial_report!(RelationalPreEffectDenial, denial => {
    use worth_query_admission::query_denial_description as description;
    match denial {
        Self::CommitConflict => description!(
            "query.contracts.provider_session_denial.relational_commit_conflict",
            Conflict,
            "Relational commit conflicted with the current basis.",
        ),
        Self::CommitPreparationRejected => description!(
            "query.contracts.provider_session_denial.relational_commit_preparation_rejected",
            InvalidInput,
            "Relational commit preparation was rejected.",
        ),
        Self::PublicationRejected => description!(
            "query.contracts.provider_session_denial.relational_publication_rejected",
            Invariant,
            "Relational publication was rejected.",
        ),
        Self::PublicationFailed => description!(
            "query.contracts.provider_session_denial.relational_publication_failed",
            Defect,
            "Relational publication failed before moving its branch.",
        ),
        Self::BranchBasisRejected => description!(
            "query.contracts.provider_session_denial.relational_branch_basis_rejected",
            InvalidInput,
            "Relational rejected the branch basis.",
        ),
        Self::BranchBasisUnavailable => description!(
            "query.contracts.provider_session_denial.relational_branch_basis_unavailable",
            Unavailable,
            "The selected Relational branch basis is unavailable.",
        ),
        Self::BranchBasisStale => description!(
            "query.contracts.provider_session_denial.relational_branch_basis_stale",
            Conflict,
            "The selected Relational branch basis is stale.",
        ),
        Self::OutputAdoptionRequired => description!(
            "query.contracts.provider_session_denial.relational_output_adoption_required",
            Conflict,
            "The existing Relational output must be adopted.",
        ),
        Self::PatchPositionCapacityExhausted => description!(
            "query.contracts.provider_session_denial.patch_position_capacity_exhausted",
            Exhausted,
            "Relational patch position capacity is exhausted.",
        ),
        Self::BranchBasisCancelled => description!(
            "query.contracts.relational_basis.cancelled",
            Cancelled,
            "Relational branch observation was cancelled.",
        ),
        Self::BranchBasisTimedOut => description!(
            "query.contracts.relational_basis.timed_out",
            DeadlineElapsed,
            "Relational branch observation exceeded its deadline.",
        ),
    }
});

impl std::error::Error for RelationalPreEffectDenial {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        None
    }
}
