//! Classify native no-effect custody before managed cleanup chooses a terminal.
use crate::domain_computation::primary_graph::application_attempt::provider_execution::outcome::WorthQueryProviderProgressionOutcome as Outcome;
use crate::domain_computation::primary_graph::{
    WorthQueryApplicationNoEffect, WorthQueryApplicationNoEffectCause as QueryCause,
};
use worth_runtime_world::facade::{NoEffectCause as Cause, NoEffectCompositePublication};

pub fn classify(terminal: NoEffectCompositePublication) -> Outcome {
    let cause = match terminal.cause() {
        Cause::DurableOpenRequired => QueryCause::DurableOpenRequired,
        Cause::StaleExpectedProductHead => {
            return Outcome::ProductStale(
                crate::domain_computation::WorthQueryProductStaleApplication::new(terminal),
            )
        }
        Cause::CancelledBeforeEffect
        | Cause::ExecutionRequest(worth_execution::WorkCeilingDenial::Stopped(
            worth_execution::MapKernelStop::Cancelled,
        )) => return Outcome::Cancelled,
        Cause::DeadlineBeforeEffect
        | Cause::ExecutionRequest(worth_execution::WorkCeilingDenial::Stopped(
            worth_execution::MapKernelStop::DeadlineElapsed,
        )) => return Outcome::TimedOut,
        Cause::ExecutionRequest(cause) => QueryCause::ExecutionRequest(cause),
        Cause::OwnerDeniedBeforeEffect => QueryCause::OwnerDeniedBeforeEffect,
        Cause::RelationalDenied(denial) => relational_cause(&denial),
        Cause::CurrentReadDependency(cause) => QueryCause::CurrentReadDependency(cause),
        Cause::StaleIncarnation => QueryCause::StaleIncarnation,
        Cause::CorrespondenceRebindRequired => QueryCause::CorrespondenceRebindRequired,
        Cause::CorrespondenceAdmissionDenied(cause) => {
            QueryCause::CorrespondenceAdmissionDenied(cause)
        }
        Cause::ReferenceGenerationExhausted => QueryCause::ReferenceGenerationExhausted,
        Cause::CapacityExhausted => QueryCause::CapacityExhausted,
        Cause::OwnerUnavailable => QueryCause::OwnerUnavailable,
        Cause::RelationalDeferred(reason) => QueryCause::RelationalDeferred(reason),
        Cause::BranchProtection(cause) => QueryCause::BranchProtection(cause),
        Cause::MergeParents(cause) => QueryCause::MergeParents(cause),
        Cause::PreEffectFailure => QueryCause::PreEffectFailure,
    };
    Outcome::NoEffect(WorthQueryApplicationNoEffect::from_world(terminal, cause))
}

fn relational_cause(
    denial: &worth_relational::facade::mvcc::RelationalPublicationDenial,
) -> QueryCause {
    use worth_relational::facade::durability::RelationalDurablePublicationRefusal as Refused;
    use worth_relational::facade::mvcc::RelationalPublicationDenial as Native;
    use worth_runtime_world::facade::CurrentProductReadDependencyDenial as Read;
    match denial {
        Native::OwnerUnavailable { .. } => QueryCause::OwnerUnavailable,
        Native::CurrentReadDependency(denial) => {
            QueryCause::CurrentReadDependency(Read::Native(*denial))
        }
        Native::ScopedCutoverDurabilityUnsupported => {
            QueryCause::CurrentReadDependency(Read::DurabilityUnsupported)
        }
        Native::CutoverDeadlineElapsed => {
            QueryCause::CurrentReadDependency(Read::CutoverDeadlineElapsed)
        }
        Native::DurablePublicationRefused(Refused::ProvenNoEffect(failure)) => {
            QueryCause::DurablePublicationRefused(failure.stop())
        }
        _ => QueryCause::OwnerDeniedBeforeEffect,
    }
}

pub(super) fn native_unique_field_refused(
    denial: &worth_relational::facade::mvcc::RelationalPublicationDenial,
    layout: &worth_query_execution_layout::facade::schema_layout::WorthQueryPrimaryGraphLayout,
) -> Option<Outcome> {
    use crate::domain_computation::primary_graph::WorthQueryApplicationCommitDenial as Commit;
    use worth_query_execution_contracts::facade::WorthQueryApplicationCommitDenialStage as Stage;
    use worth_relational::facade::mvcc::{
        RelationalPublicationDenial as Native, TransactionCommitError,
    };
    let failure = match denial {
        Native::UniqueFieldConflict(conflict) => {
            crate::domain_computation::WorthQueryInvariantExecutionFailure::relational_validation(
                TransactionCommitError::from(conflict.clone()),
            )
            .with_declared_unique_key(|kind, locator| layout.unique_field_name(kind, locator))
        }
        Native::UniqueFieldIndexUnavailable { .. } => {
            return Some(Outcome::Denied(Commit::unique_field_index_unavailable(
                Stage::ProviderCommit,
            )));
        }
        _ => return None,
    };
    Some(Outcome::Denied(Commit::invariant_execution_denied(
        Stage::ProviderCommit,
        failure,
    )))
}

pub(super) fn unique_field_preparation_refused(
    error: &worth_relational::facade::mvcc::TransactionCommitError,
    layout: &worth_query_execution_layout::facade::schema_layout::WorthQueryPrimaryGraphLayout,
) -> Option<Outcome> {
    use crate::domain_computation::primary_graph::WorthQueryApplicationCommitDenial as Commit;
    use worth_query_execution_contracts::facade::WorthQueryApplicationCommitDenialStage as Stage;
    use worth_relational::facade::{
        mvcc::{RelationalPublicationDenial, TransactionCommitError},
        transactions::InvariantViolationFields,
    };
    if let TransactionCommitError::PublicationDenied {
        denial: RelationalPublicationDenial::UniqueFieldIndexUnavailable { .. },
        ..
    } = error
    {
        return Some(Outcome::Denied(Commit::unique_field_index_unavailable(
            Stage::ProviderCommit,
        )));
    }
    let unique_key = matches!(
        error.invariant_violation_fields(),
        Some(InvariantViolationFields::UniqueEntityField { .. })
    );
    if !unique_key
        && crate::domain_computation::primary_graph::WorthQueryOwnedRelationRefusal::from_commit(
            error,
        )
        .is_none()
    {
        return None;
    }
    let failure =
        crate::domain_computation::WorthQueryInvariantExecutionFailure::relational_validation(
            error.clone(),
        )
        .with_declared_unique_key(|kind, locator| layout.unique_field_name(kind, locator));
    Some(Outcome::Denied(Commit::invariant_execution_denied(
        Stage::ProviderCommit,
        failure,
    )))
}
