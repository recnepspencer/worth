use super::*;
use crate::domain_computation::primary_graph as graph;
use graph::application_attempt::provider_compare_denial::provider_session_execution_denied;
use worth_query_execution_contracts::facade::WorthQueryProviderIdempotencyResolutionDenial as IdempotencyDenial;
use worth_query_execution_contracts::facade::WorthQueryApplicationCommitDenialStage as ExecutionDenialStage;
use worth_query_execution_attempt::facade::domain_computation::primary_graph::application_query::derived_view::PredicatePreparationRetirement;
use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductPublicationBindingInternalPort as _;

pub fn resolve_retained_idempotency<Schema, Operation, Input, Scope>(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    application: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    admission: &mut WorthQueryAdmittedApplicationOperation<Schema, Operation, Input, Scope>,
    product: &crate::basis::WorthQueryProductBranchLease,
    idempotency: WorthQueryApplicationIdempotencyBinding,
    aftermath_causality: Option<&WorthQueryPendingAftermathCausality>,
    held: Option<&graph::provider::WorthQueryApplicationBranchCommitCoordination<'_>>,
) -> Option<WorthQueryApplicationCommitOutcome>
where
    Schema: ApplicationSchema,
    Input: Clone + Send + Sync + 'static,
{
    let product = product.publication_binding();
    if let Some(coordination) = held {
        return resolve_under_coordination(
            execution,
            application,
            admission,
            &product,
            idempotency,
            aftermath_causality,
            coordination,
        );
    }
    let command_lane = application
        .runtime
        .primary_provider
        .correction_commit_lane(&idempotency);
    let _command = command_lane.as_ref().map(|lane| lane.enter());
    let commit_lane = application
        .runtime
        .primary_provider
        .application_branch_commit_lane(product.observation());

    let coordination = commit_lane.enter();
    resolve_under_coordination(
        execution,
        application,
        admission,
        &product,
        idempotency,
        aftermath_causality,
        &coordination,
    )
}

fn resolve_under_coordination<Schema, Operation, Input, Scope>(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    application: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    admission: &mut WorthQueryAdmittedApplicationOperation<Schema, Operation, Input, Scope>,
    product: &crate::domain_computation::execution_runtime::product_world::WorthQueryProductPublicationBinding,
    idempotency: WorthQueryApplicationIdempotencyBinding,
    aftermath_causality: Option<&WorthQueryPendingAftermathCausality>,
    coordination: &graph::provider::WorthQueryApplicationBranchCommitCoordination<'_>,
) -> Option<WorthQueryApplicationCommitOutcome>
where
    Schema: ApplicationSchema,
    Input: Clone + Send + Sync + 'static,
{
    let proof = match application.authorize_retained_idempotency(execution, admission, coordination)
    {
        Ok(proof) => proof,
        Err(denial) => {
            return Some(commit_outcome_from_authorization_denial(
                denial,
                DenialStage::DecisionReadSet,
            ))
        }
    };
    match proof.govern((), |()| {
        PredicatePreparationRetirement::in_branch(coordination, |retired| {
            application
                .runtime
                .primary_provider
                .resolve_idempotency_binding_at_product(execution, idempotency, product, retired)
        })
    }) {
        Err(((), denial)) => Some(commit_outcome_from_authorization_denial(
            denial,
            DenialStage::DecisionReadSet,
        )),
        Ok(Ok(WorthQueryProviderIdempotencyResolution::PreparationBusy))
        | Ok(Err(IdempotencyDenial::PreparationBusy)) => {
            Some(WorthQueryApplicationCommitOutcome::Denied(
                WorthQueryApplicationCommitDenial::idempotency_preparation_busy(),
            ))
        }
        Ok(Ok(WorthQueryProviderIdempotencyResolution::Absent)) => None,
        Ok(Ok(WorthQueryProviderIdempotencyResolution::ReleasedOriginal(_))) => {
            Some(WorthQueryApplicationCommitOutcome::Denied(
                WorthQueryApplicationCommitDenial::original_effect_released(),
            ))
        }
        Ok(Ok(WorthQueryProviderIdempotencyResolution::Readmitted(receipt))) => Some(
            if super::super::super::aftermath_resolution::recovered_answers_aftermath(
                aftermath_causality,
                &receipt,
            ) {
                WorthQueryApplicationCommitOutcome::RecoveredCommitted(receipt)
            } else {
                WorthQueryApplicationCommitOutcome::Denied(
                    WorthQueryApplicationCommitDenial::idempotency_intent_drift(),
                )
            },
        ),
        Ok(Ok(WorthQueryProviderIdempotencyResolution::Drift)) => {
            Some(WorthQueryApplicationCommitOutcome::Denied(
                WorthQueryApplicationCommitDenial::idempotency_intent_drift(),
            ))
        }
        Ok(Ok(WorthQueryProviderIdempotencyResolution::PreparationPending { handle, stage })) => {
            Some(
                WorthQueryApplicationCommitOutcome::ProductPreparationPending(
                    application
                        .runtime
                        .primary_provider
                        .preparation_pending(product, handle, stage),
                ),
            )
        }
        Ok(Ok(WorthQueryProviderIdempotencyResolution::RecoveredUnpublished { handle })) => Some(
            match application
                .runtime
                .primary_provider
                .recovered_unpublished_application(product, handle)
            {
                Ok(effects) => WorthQueryApplicationCommitOutcome::ProductUnpublished(effects),
                Err(_) => WorthQueryApplicationCommitOutcome::Denied(
                    WorthQueryApplicationCommitDenial::idempotency_preparation_busy(),
                ),
            },
        ),
        Ok(Ok(WorthQueryProviderIdempotencyResolution::Unpublished)) => {
            Some(denied(DenialStage::Idempotency))
        }
        Ok(Err(IdempotencyDenial::ActiveSnapshotCapacityExhausted {
            maximum_active_snapshots,
        })) => Some(WorthQueryApplicationCommitOutcome::Denied(
            WorthQueryApplicationCommitDenial::active_snapshot_capacity_exhausted(
                DenialStage::Idempotency,
                maximum_active_snapshots,
            ),
        )),
        Ok(Err(IdempotencyDenial::ExecutionDenied(kind))) => Some(
            WorthQueryApplicationCommitOutcome::Denied(provider_session_execution_denied(
                kind,
                ExecutionDenialStage::Idempotency,
                "pending publication execution refused",
            )),
        ),
        Ok(Err(IdempotencyDenial::Unavailable | IdempotencyDenial::NativeKeyLookup { .. })) => {
            Some(denied(DenialStage::Idempotency))
        }
        Ok(Err(IdempotencyDenial::ForeignAffinity)) => {
            Some(WorthQueryApplicationCommitOutcome::Denied(
                WorthQueryApplicationCommitDenial::idempotency_foreign_affinity(),
            ))
        }
        Ok(Err(IdempotencyDenial::RecordedIntentUnverifiable)) => {
            Some(WorthQueryApplicationCommitOutcome::Denied(
                WorthQueryApplicationCommitDenial::idempotency_intent_unverifiable(),
            ))
        }
        Ok(Err(IdempotencyDenial::RetentionCapacityExhausted)) => {
            Some(WorthQueryApplicationCommitOutcome::Denied(
                WorthQueryApplicationCommitDenial::retention_capacity_exhausted(
                    DenialStage::Idempotency,
                ),
            ))
        }
        Ok(Err(IdempotencyDenial::RetentionIdentityExhausted)) => {
            Some(WorthQueryApplicationCommitOutcome::Denied(
                WorthQueryApplicationCommitDenial::retention_identity_exhausted(
                    DenialStage::Idempotency,
                ),
            ))
        }
        Ok(Err(IdempotencyDenial::SnapshotIdentityExhausted)) => {
            Some(WorthQueryApplicationCommitOutcome::Denied(
                WorthQueryApplicationCommitDenial::snapshot_identity_exhausted(
                    DenialStage::Idempotency,
                ),
            ))
        }
    }
}
