use bank_server::{
    BankEstateProgressionDenial, WorthQueryCommittedDispatchOutboxReadDenial,
    WorthQueryExternalDispatchAttemptDenial, WorthQueryRecoveryHandleDenialKind,
};
use worth_query_host::facade::primary_graph::WorthQueryPrincipalResolutionDenialKind;
use worth_query_host::facade::primary_graph::WorthQueryPrincipalResolutionRefusalKind as PrincipalRefusal;

use super::super::protocol::{BankHttpDenial, BankHttpDenialKind, BankHttpNextAction};
use super::authorization_denial::authorization_denial;

pub(super) fn estate_denial(denial: BankEstateProgressionDenial) -> BankHttpDenial {
    use BankEstateProgressionDenial as D;
    match denial {
        D::ProgramAction(denial) => super::mutation_application::commit_denial(denial.kind()),
        D::ProgramMismatch
        | D::PrincipalBindingInstallation(_)
        | D::IdentityEncoding(_)
        | D::MutationIdentityEncoding(_) => BankHttpDenial::new(
            BankHttpDenialKind::InternalDenied,
            BankHttpNextAction::ContactOperator,
        ),
        D::PrincipalResolution(denial) => principal_resolution_denial(denial.kind()),
        D::ApplicationEntry(denial) => {
            super::mutation_application::request_mutation_denial(denial.kind())
        }
        D::ProductSelection(_) => {
            BankHttpDenial::new(BankHttpDenialKind::Stale, BankHttpNextAction::Refresh)
        }
        D::Authorization(denial)
        | D::ApprovalAuthorization(denial)
        | D::CloseAuthorization(denial)
        | D::ReviewAuthorization(denial) => authorization_denial(denial.kind()),
        D::Projection(bank_server::BankEstateOperationProjectionDenial::Authorization(cause))
        | D::Projection(bank_server::BankEstateOperationProjectionDenial::AuthorizationLineageUnavailable(cause)) => authorization_denial(cause.kind()),
        D::Projection(bank_server::BankEstateOperationProjectionDenial::InvariantAdmission(
            worth_query_host::facade::primary_graph::WorthQueryInvariantProjectionDenialKind::ExecutionRequest(cause),
        )) => super::relational_execution_denial::denial(cause),
        D::Attempt(cause) => match cause.storage_unavailable() {
            Some(failure) => super::relational_execution_denial::denial(
                worth_query_host::facade::primary_graph::RelationalExecutionDenialCause::StorageUnavailable(*failure)
            ),
            None => attempt_kind(cause.kind()),
        },
        D::CapabilityDelegationProjection(cause) => super::operator_denial::denial(&cause),
        D::CapabilityRevocationProjection(cause) => super::operator_denial::denial(&cause),
        D::DecisionProjection(cause) => super::operator_denial::denial(&cause),
        D::CommandInput(_) | D::Projection(_) | D::Proposal(_) => malformed(),
        D::IdempotencyIntentDrift => BankHttpDenial::new(
            BankHttpDenialKind::Stale,
            BankHttpNextAction::CorrectRequest,
        ),
        D::Recovery(denial) => recovery_denial(denial.kind()),
        D::RecoveryTransition(denial) => recovery_denial(denial.kind()),
        D::Idempotency(denial) => super::query_denial::original_receipt(denial.kind()),
        D::LifecycleProjection(cause) => super::operator_denial::denial(&cause),
        D::CapabilityInstallation(_)
        | D::OperationInstallation(_) => {
            BankHttpDenial::new(BankHttpDenialKind::Unavailable, BankHttpNextAction::Retry)
        }
    }
}

fn malformed() -> BankHttpDenial {
    BankHttpDenial::new(
        BankHttpDenialKind::MalformedRequest,
        BankHttpNextAction::CorrectRequest,
    )
}

/// Every recovery kind chooses its own next action; none falls through a
/// wildcard, so a new kind cannot silently inherit a misleading prompt. Each
/// instruction is the one action that can succeed for that cause.
fn recovery_denial(kind: WorthQueryRecoveryHandleDenialKind) -> BankHttpDenial {
    use BankHttpDenialKind as Denial;
    use BankHttpNextAction as Next;
    use WorthQueryRecoveryHandleDenialKind as Kind;
    let (denial, next) = match kind {
        Kind::DurableClaimPublication => (Denial::Unavailable, Next::Retry),
        Kind::RetainedMaterialUnavailable => (Denial::Unavailable, Next::ContactOperator),
        Kind::OriginalRead(cause) => return super::query_denial::original_receipt(cause),
        Kind::AdmissionAuthorization(cause) => return authorization_denial(cause),
        Kind::CompletionExecutionDenied { kind: worth_query_host::facade::primary_graph::WorthQueryProviderSessionDenialKind::Content(cause), .. } => return super::relational_execution_denial::denial(worth_query_host::facade::primary_graph::RelationalExecutionDenialCause::Content(cause)),
        Kind::CompletionExecutionDenied { kind: worth_query_host::facade::primary_graph::WorthQueryProviderSessionDenialKind::ContentInconsistency, .. } => (Denial::InternalDenied, Next::ContactOperator),
        Kind::CompletionExecutionRequest(cause) => {
            return super::advancement_denial::advancement(cause)
        }
        // Durable custody support is a runtime configuration fact, not a caller retry.
        Kind::DurableStateAdmission(cause) => match cause {
            worth_query_host::facade::product::WorthQueryDurableStateAdmissionDenial::UnsupportedCorrectionRelationPreimage
            | worth_query_host::facade::product::WorthQueryDurableStateAdmissionDenial::UnsupportedCorrectionCoupledOutputs
            | worth_query_host::facade::product::WorthQueryDurableStateAdmissionDenial::UnsupportedCorrectionCompensation
            | worth_query_host::facade::product::WorthQueryDurableStateAdmissionDenial::UnsupportedCorrectionOutputMaterial
            => (Denial::Unavailable, Next::ContactOperator),
            worth_query_host::facade::product::WorthQueryDurableStateAdmissionDenial::UndeclaredSupplierCapabilities => (Denial::InternalDenied, Next::ContactOperator),
        },
        // The installed contract or the fork it was made in refuses this
        // recovery, or the principal is not the one it belongs to. No retry, refresh, or new credential changes
        // that.
        Kind::RecoveryNotAdmitted
        | Kind::CompensationNotAdmitted
        | Kind::ReconciliationNotAdmitted
        | Kind::EnvironmentIsolated(_)
        | Kind::ForeignPrincipal => (Denial::PermissionDenied, Next::None),
        // The recovery already moved on: it was opened, or it ended. Reading
        // the commit again reports its current recovery status.
        Kind::StaleIncarnation | Kind::RecoveryAlreadyMinted | Kind::AlreadyTerminal => (Denial::Stale, Next::Refresh),
        // The live recovery can never be admitted again: its window closed, or
        // installed truth moved past the commit it was bound to. The effect
        // stays unsettled, so an operator settles it.
        Kind::Expired
        | Kind::SchemaMismatch
        | Kind::BranchMismatch
        | Kind::ForeignBranchEqualOrdinal
        | Kind::ApplicationBindingGenerationMismatch
        | Kind::OperationMismatch
        | Kind::GovernedInputMismatch
        | Kind::CompatibilityGenerationMismatch => (Denial::Stale, Next::ContactOperator),
        // The admitted request lapsed before the recovery took effect. The
        // same request with fresh request authority can succeed.
        Kind::AdmissionCancelled | Kind::AdmissionDeadlineExceeded => return super::operator_denial::denial(&kind),
        Kind::AdmissionAuthenticationExpired => (Denial::Unauthenticated, Next::Authenticate),
        // The effect's completion or its evidence is still settling; the same
        // request succeeds or answers already-completed once it has.
        Kind::UnresolvedExternalPosture
        | Kind::CompletionPublicationPending
        | Kind::CompletionExecutionDenied { .. }
        | Kind::CompletionExecutionControlStopped { .. }
        | Kind::CompletionAllocationDenied { .. }
        | Kind::CompletionStagingCardinalityOverflow
        | Kind::CompletionInputDirectoryAllocationDenied { .. }
        | Kind::TerminalIndexUnavailable
        | Kind::TimeObservationDenied => (Denial::Unavailable, Next::Retry),
        Kind::ProvenNoEffect(cause) => match cause {
            // The original payload is immutable: repeating this recovery request
            // cannot correct the external owner's semantic rejection.
            worth_foundational::facade::ExternalEffectNoEffectCause::PayloadRejected => (Denial::Unavailable, Next::ContactOperator),
            worth_foundational::facade::ExternalEffectNoEffectCause::ContactNotStarted => (Denial::Unavailable, Next::Retry),
        },
        Kind::TransportNotInstalled => (Denial::Unavailable, Next::ContactOperator),
        Kind::DispatchOwnerReadDenied(read) => return dispatch_owner_read_denial(read),
        Kind::AttemptAdmissionDenied(attempt) => return dispatch_attempt_denial(attempt),
        // The recovered commit declared no external effect to retry.
        Kind::DispatchOutboxMissing => (Denial::NotFound, Next::None),
        // The server holds the handle and mints both the admission and the
        // authority it checks against, so a disagreement between them is a
        // server fault. Safe retry answers an already-completed effect with
        // its own outcome before any denial mapping, so no route reaches that
        // kind as a denial either.
        Kind::ForeignRuntime
        | Kind::ForeignIdempotencyRead
        | Kind::CorrelationMismatch
        | Kind::FreshAuthorityDenied
        | Kind::DisclosureAdmissionRequired
        | Kind::AlreadyCompleted
        | Kind::CanonicalDerivationDenied => (Denial::InternalDenied, Next::ContactOperator),
    };
    BankHttpDenial::new(denial, next)
}

fn dispatch_owner_read_denial(read: WorthQueryCommittedDispatchOutboxReadDenial) -> BankHttpDenial {
    use BankHttpDenialKind as Kind;
    use BankHttpNextAction as Next;
    use WorthQueryCommittedDispatchOutboxReadDenial as Read;
    match read {
        Read::ReadExecution(Ok(cause)) => {
            super::mutation_application::pending_execution_denial(cause)
        }
        Read::ExactCommitUnavailable | Read::SnapshotIdentityExhausted => {
            BankHttpDenial::new(Kind::Unavailable, Next::ContactOperator)
        }
        Read::ForeignPhase | Read::ForeignRuntime | Read::Missing => {
            BankHttpDenial::new(Kind::InternalDenied, Next::ContactOperator)
        }
        _ => super::operator_denial::denial(&read),
    }
}

fn dispatch_attempt_denial(attempt: WorthQueryExternalDispatchAttemptDenial) -> BankHttpDenial {
    use bank_server::WorthQueryDurableDispatchRecordDenial as Record;
    use BankHttpDenialKind as Kind;
    use BankHttpNextAction as Next;
    use WorthQueryExternalDispatchAttemptDenial as Attempt;
    match attempt {
        // The original record needs an operator to reconcile it or to reopen the Home.
        Attempt::DurableAttemptRecordDenied(Record::PublicationUnresolved)
        | Attempt::AttemptIdentityExhausted => {
            BankHttpDenial::new(Kind::Unavailable, Next::ContactOperator)
        }
        Attempt::InboundOperationSlotMissing => {
            BankHttpDenial::new(Kind::Stale, Next::ContactOperator)
        }
        Attempt::DurableAttemptRecordDenied(_)
        | Attempt::OriginalPublicationPending
        | Attempt::InFlightCapacityExhausted => super::operator_denial::denial(&attempt),
        _ => BankHttpDenial::new(Kind::InternalDenied, Next::ContactOperator),
    }
}

fn principal_resolution_denial(kind: WorthQueryPrincipalResolutionDenialKind) -> BankHttpDenial {
    use WorthQueryPrincipalResolutionDenialKind as Query;
    match kind {
        Query::Refused(PrincipalRefusal::ExpiredAuthentication) => BankHttpDenial::new(
            BankHttpDenialKind::Unauthenticated,
            BankHttpNextAction::Authenticate,
        ),
        Query::Refused(PrincipalRefusal::StaleInstalledSchema)
        | Query::Refused(PrincipalRefusal::StalePrincipalProof)
        | Query::Refused(PrincipalRefusal::BranchMaterializationSuspended) => {
            BankHttpDenial::new(BankHttpDenialKind::Stale, BankHttpNextAction::Refresh)
        }
        Query::Stopped(Err(worth_query_host::facade::primary_graph::WorthQueryProviderSessionControlStopKind::Cancelled)) => {
            BankHttpDenial::new(BankHttpDenialKind::Cancelled, BankHttpNextAction::Retry)
        }
        Query::Stopped(Err(worth_query_host::facade::primary_graph::WorthQueryProviderSessionControlStopKind::TimedOut)) => BankHttpDenial::new(
            BankHttpDenialKind::DeadlineExceeded,
            BankHttpNextAction::Retry,
        ),
        Query::Refused(PrincipalRefusal::PrimaryGraphNotInstalled)
        | Query::Refused(PrincipalRefusal::BindingNotInstalled)
        | Query::Refused(PrincipalRefusal::IdentityIndexUnavailable)
        | Query::Refused(PrincipalRefusal::CorruptIdentityIndex)
        | Query::Refused(PrincipalRefusal::ActiveSnapshotCapacityExhausted{ .. })
        | Query::Refused(PrincipalRefusal::SnapshotIdentityExhausted)
        | Query::Refused(PrincipalRefusal::RetentionCapacityExhausted)
        | Query::Refused(PrincipalRefusal::RetentionIdentityExhausted) => BankHttpDenial::new(
            BankHttpDenialKind::Unavailable,
            BankHttpNextAction::ContactOperator,
        ),
        Query::Refused(PrincipalRefusal::ForeignRuntime)
        | Query::Refused(PrincipalRefusal::UnknownPrincipal)
        | Query::Refused(PrincipalRefusal::DisabledPrincipal)
        | Query::Refused(PrincipalRefusal::OutsideForkCeiling)
        | Query::Refused(PrincipalRefusal::ConfinedPrincipal)
        | Query::Refused(PrincipalRefusal::AmbiguousPrincipal)
        | Query::Refused(PrincipalRefusal::MissingPrincipalTarget)
        | Query::Refused(PrincipalRefusal::AmbiguousPrincipalTarget)
        | Query::Refused(PrincipalRefusal::WrongPrincipalTargetKind) => BankHttpDenial::new(
            BankHttpDenialKind::PermissionDenied,
            BankHttpNextAction::None,
        ),
        Query::Stopped(Ok(_)) | Query::Refused(PrincipalRefusal::ForeignPhase) => BankHttpDenial::new(
            BankHttpDenialKind::InternalDenied,
            BankHttpNextAction::ContactOperator,
        ),
    }
}

#[cfg(test)]
#[path = "estate_denial/recovery_instruction_tests.rs"]
mod recovery_instruction_tests;

pub(in crate::http::server) fn attempt_kind(
    kind: bank_server::WorthQueryApplicationAttemptDenialKind,
) -> BankHttpDenial {
    use bank_server::WorthQueryApplicationAttemptDenialKind as Attempt;
    match kind {
        Attempt::Cancelled | Attempt::DeadlineExceeded => super::operator_denial::denial(&kind),
        Attempt::ExecutionRequest(cause) => {
            super::mutation_application::pending_execution_denial(cause)
        }
        Attempt::EffectExecution(cause) => super::advancement_denial::request(cause),
        Attempt::ValueDecode(cause) => super::query_denial::value_decode(cause),
        Attempt::ContentInconsistency => BankHttpDenial::new(
            BankHttpDenialKind::InternalDenied,
            BankHttpNextAction::ContactOperator,
        ),
        _ => BankHttpDenial::new(BankHttpDenialKind::Unavailable, BankHttpNextAction::Retry),
    }
}
