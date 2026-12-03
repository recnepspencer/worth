use super::commit_resolution::{finish_authorized_compare, WorthQueryAuthorizedCompareContext};
use crate::domain_computation::primary_graph as graph;
use graph::application_attempt::provider_compare_denial::provider_session_execution_denied;
use graph::application_attempt::provider_execution::outcome::{
    progression_denied, progression_from_authorization_denial, WorthQueryProviderProgressionOutcome,
};
use graph::application_attempt::{
    WorthQueryApplicationCommitDenial, WorthQueryApplicationCommitDenialStage as DenialStage,
};
use graph::provider::WorthQueryProviderIdempotencyResolution;
use graph::provider::WorthQueryProviderIdempotencyResolutionDenial as IdempotencyDenial;
use graph::WorthQueryApplicationCommitDenialStage as ExecutionDenialStage;
use worth_query_execution_attempt::facade::domain_computation::primary_graph::application_query::derived_view::PredicatePreparationRetirement;
use worth_query_execution_attempt::facade::ports::AdmittedOperationExecutionPort as _;
use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;
use worth_query_execution_runtime::facade::ports::SessionPrepareOutcomeInternalPort as _;

/// The one commit authorization of a held branch commit lane: it borrows the
/// lane's coordination and the attempt's admission, so it cannot outlive them.
pub type HeldCommitAuthorization<'a, Schema, Operation, Input, Scope> =
    crate::domain_computation::authorization::WorthQueryApplicationCommitAuthorization<
        'a,
        'a,
        Schema,
        Operation,
        Input,
        Scope,
    >;

/// Mints the held lane's commit authorization once, before any in-lane read.
/// Branch publications serialize on this lane, so the branch state this
/// readmission judged cannot move until the lane is released.
pub fn authorize_held_commit<'a, Schema, Operation, Input, Scope>(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    authority: &super::WorthQueryApplicationCommitProgressionAuthority<
        'a,
        '_,
        Schema,
        Operation,
        Input,
        Scope,
    >,
) -> Result<
    HeldCommitAuthorization<'a, Schema, Operation, Input, Scope>,
    WorthQueryProviderProgressionOutcome,
>
where
    Schema: worth_query_installation::facade::ApplicationSchema,
{
    authority
        .authorization
        .authorize_application_commit(
            execution,
            authority.application(),
            authority.admission(),
            authority.coordination(),
        )
        .map_err(|denial| {
            progression_from_authorization_denial(denial, DenialStage::DecisionReadSet)
        })
}

/// A capability basis samples trusted calendar time, which advances while the
/// lane is held, so each in-lane step that answers under it readmits at its own
/// time. Every other basis is a function of the lane-frozen branch snapshot:
/// `None` means the held proof stands, and its `govern`/`inspect` still recheck
/// the request's own lapse.
pub fn readmit_time_sampled_basis<'a, Schema, Operation, Input, Scope>(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    authority: &super::WorthQueryApplicationCommitProgressionAuthority<
        'a,
        '_,
        Schema,
        Operation,
        Input,
        Scope,
    >,
) -> Option<
    Result<
        HeldCommitAuthorization<'a, Schema, Operation, Input, Scope>,
        WorthQueryProviderProgressionOutcome,
    >,
>
where
    Schema: worth_query_installation::facade::ApplicationSchema,
{
    matches!(
        authority.authorization.authorization().commit_basis(),
        crate::domain_computation::authorization::WorthQueryCommitAuthorizationBasis::Capability { .. }
    )
    .then(|| authorize_held_commit(execution, authority))
}

fn resolve_authorized_provider_commit<'a, Schema, Operation, Input, Scope>(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    candidate: crate::domain_computation::WorthQueryValidatedProviderCandidate<'_>,
    authority: &super::WorthQueryApplicationCommitProgressionAuthority<
        'a,
        '_,
        Schema,
        Operation,
        Input,
        Scope,
    >,
    held: HeldCommitAuthorization<'a, Schema, Operation, Input, Scope>,
    dispatch_outbox: Option<
        crate::domain_computation::application_aftermath::WorthQueryDispatchOutboxRecord,
    >,
    allocation_policy: worth_execution::ExecutionAllocationPolicy<'_, '_>,
) -> WorthQueryProviderProgressionOutcome
where
    Schema: worth_query_installation::facade::ApplicationSchema,
    Input: Clone + Send + Sync + 'static,
{
    let proof = match readmit_time_sampled_basis(execution, authority) {
        None => held,
        Some(Ok(readmitted)) => readmitted,
        Some(Err(outcome)) => {
            candidate.discard();
            return outcome;
        }
    };
    match proof.govern(candidate, |candidate| {
        resolve_idempotency_under_authority(
            execution,
            candidate,
            authority,
            dispatch_outbox,
            allocation_policy,
        )
    }) {
        Ok(outcome) => outcome,
        Err((candidate, denial)) => {
            candidate.discard();
            progression_from_authorization_denial(denial, DenialStage::DecisionReadSet)
        }
    }
}

pub fn authorize_and_resolve_provider_commit<'a, Schema, Operation, Input, Scope>(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    candidate: crate::domain_computation::WorthQueryValidatedProviderCandidate<'_>,
    authority: &super::WorthQueryApplicationCommitProgressionAuthority<
        'a,
        '_,
        Schema,
        Operation,
        Input,
        Scope,
    >,
    held: HeldCommitAuthorization<'a, Schema, Operation, Input, Scope>,
    dispatch_outbox: Option<
        crate::domain_computation::application_aftermath::WorthQueryDispatchOutboxRecord,
    >,
    allocation_policy: worth_execution::ExecutionAllocationPolicy<'_, '_>,
) -> WorthQueryProviderProgressionOutcome
where
    Schema: worth_query_installation::facade::ApplicationSchema,
    Input: Clone + Send + Sync + 'static,
{
    resolve_authorized_provider_commit(
        execution,
        candidate,
        authority,
        held,
        dispatch_outbox,
        allocation_policy,
    )
}

fn resolve_idempotency_under_authority<Schema, Operation, Input, Scope>(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    candidate: crate::domain_computation::WorthQueryValidatedProviderCandidate<'_>,
    authority: &super::WorthQueryApplicationCommitProgressionAuthority<
        '_,
        '_,
        Schema,
        Operation,
        Input,
        Scope,
    >,
    dispatch_outbox: Option<
        crate::domain_computation::application_aftermath::WorthQueryDispatchOutboxRecord,
    >,
    allocation_policy: worth_execution::ExecutionAllocationPolicy<'_, '_>,
) -> WorthQueryProviderProgressionOutcome
where
    Input: Clone + Send + Sync + 'static,
{
    let provider_session = candidate.provider_session_terminal_binding();
    match PredicatePreparationRetirement::in_branch(authority.coordination(), |retired| {
        authority
            .provider()
            .resolve_application_idempotency(execution, &provider_session, retired)
    }) {
        Ok(WorthQueryProviderIdempotencyResolution::PreparationBusy)
        | Err(IdempotencyDenial::PreparationBusy) => {
            candidate.discard();
            WorthQueryProviderProgressionOutcome::Denied(
                WorthQueryApplicationCommitDenial::idempotency_preparation_busy(),
            )
        }
        Ok(WorthQueryProviderIdempotencyResolution::Absent) => {
            let control = crate::domain_computation::primary_graph::request_allocation_control::RequestAllocationControl::new(
                authority.admission().publication_request(), allocation_policy,
            );
            let context = WorthQueryAuthorizedCompareContext::from_progression(
                authority,
                dispatch_outbox,
                provider_session,
            );
            let compared = candidate.compare_and_commit_with(|prepared| {
                if authority.mode.is_dry_run() {
                    prepared.commit_using(|_, session| {
                        authority.provider().dry_run_prepared_session(session, control.policy())
                    })
                } else {
                    prepared.commit(control.policy())
                }
            }, |read_authority, fresh| {
                authority.provider().recompare_application_read_set(execution,
                    read_authority, fresh,
                    crate::domain_computation::primary_graph::application_attempt::retained_decision_facts::StorageControl::new(
                        control.policy(), Some(authority.admission().publication_request()),
                    ),
                )
            });
            finish_authorized_compare(execution, compared, context)
        }
        Ok(WorthQueryProviderIdempotencyResolution::ReleasedOriginal(_)) => {
            candidate.discard();
            WorthQueryProviderProgressionOutcome::Denied(
                WorthQueryApplicationCommitDenial::original_effect_released(),
            )
        }
        Ok(WorthQueryProviderIdempotencyResolution::Readmitted(receipt)) => {
            candidate.discard();
            if graph::application_attempt::provider_execution::aftermath_resolution::recovered_answers_aftermath(authority.aftermath_causality(), &receipt) {
                WorthQueryProviderProgressionOutcome::RecoveredCommitted(receipt)
            } else {
                WorthQueryProviderProgressionOutcome::Denied(WorthQueryApplicationCommitDenial::idempotency_intent_drift())
            }
        }
        Ok(WorthQueryProviderIdempotencyResolution::Drift) => {
            candidate.discard();
            WorthQueryProviderProgressionOutcome::Denied(
                WorthQueryApplicationCommitDenial::idempotency_intent_drift(),
            )
        }
        Ok(WorthQueryProviderIdempotencyResolution::PreparationPending { handle, stage }) => {
            candidate.discard();
            WorthQueryProviderProgressionOutcome::ProductPreparationPending(
                authority
                    .application()
                    .runtime
                    .primary_provider
                    .preparation_pending(&authority.product.publication_binding(), handle, stage),
            )
        }
        Ok(WorthQueryProviderIdempotencyResolution::RecoveredUnpublished { handle }) => {
            candidate.discard();
            match authority
                .application()
                .runtime
                .primary_provider
                .recovered_unpublished_application(&authority.product.publication_binding(), handle)
            {
                Ok(effects) => WorthQueryProviderProgressionOutcome::ProductUnpublished(effects),
                Err(_) => WorthQueryProviderProgressionOutcome::Denied(
                    WorthQueryApplicationCommitDenial::idempotency_preparation_busy(),
                ),
            }
        }
        Ok(WorthQueryProviderIdempotencyResolution::Unpublished) => {
            candidate.discard();
            progression_denied(DenialStage::Idempotency)
        }
        Err(IdempotencyDenial::ActiveSnapshotCapacityExhausted {
            maximum_active_snapshots,
        }) => {
            candidate.discard();
            WorthQueryProviderProgressionOutcome::Denied(
                WorthQueryApplicationCommitDenial::active_snapshot_capacity_exhausted(
                    DenialStage::Idempotency,
                    maximum_active_snapshots,
                ),
            )
        }
        Err(IdempotencyDenial::ExecutionDenied(kind)) => {
            candidate.discard();
            WorthQueryProviderProgressionOutcome::Denied(provider_session_execution_denied(
                kind,
                ExecutionDenialStage::Idempotency,
                "pending publication execution refused",
            ))
        }
        Err(IdempotencyDenial::Unavailable | IdempotencyDenial::NativeKeyLookup { .. }) => {
            candidate.discard();
            progression_denied(DenialStage::Idempotency)
        }
        Err(IdempotencyDenial::ForeignAffinity) => {
            candidate.discard();
            WorthQueryProviderProgressionOutcome::Denied(
                WorthQueryApplicationCommitDenial::idempotency_foreign_affinity(),
            )
        }
        Err(IdempotencyDenial::RecordedIntentUnverifiable) => {
            candidate.discard();
            WorthQueryProviderProgressionOutcome::Denied(
                WorthQueryApplicationCommitDenial::idempotency_intent_unverifiable(),
            )
        }
        Err(IdempotencyDenial::RetentionCapacityExhausted) => {
            candidate.discard();
            WorthQueryProviderProgressionOutcome::Denied(
                WorthQueryApplicationCommitDenial::retention_capacity_exhausted(
                    DenialStage::Idempotency,
                ),
            )
        }
        Err(IdempotencyDenial::RetentionIdentityExhausted) => {
            candidate.discard();
            WorthQueryProviderProgressionOutcome::Denied(
                WorthQueryApplicationCommitDenial::retention_identity_exhausted(
                    DenialStage::Idempotency,
                ),
            )
        }
        Err(IdempotencyDenial::SnapshotIdentityExhausted) => {
            candidate.discard();
            WorthQueryProviderProgressionOutcome::Denied(
                WorthQueryApplicationCommitDenial::snapshot_identity_exhausted(
                    DenialStage::Idempotency,
                ),
            )
        }
    }
}
