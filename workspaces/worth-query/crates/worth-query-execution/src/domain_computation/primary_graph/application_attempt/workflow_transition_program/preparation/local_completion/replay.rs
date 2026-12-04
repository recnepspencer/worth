//! Exact native settlement replay precedes ended-state observation, never fresh admission.
use super::{
    publication, ApplicationSchema, WorkflowProgressOutcome, WorkflowTransitionPreparationDenial,
    WorthQueryAdmittedApplicationOperation, WorthQueryApplicationCommitReceipt,
    WorthQueryApplicationIdempotencyBinding, WorthQueryPrimaryGraphApplicationRuntime,
};
use crate::domain_computation::primary_graph::{
    WorthQueryApplicationIdempotencyResolution, WorthQueryApplicationUncommitted,
};
use worth_query_execution_attempt::facade::ports::PrimaryGraphProviderInternalPort as _;
use worth_query_execution_lineage::facade::ports::PrimaryGraphIntegrationHandleInternalPort as _;

#[allow(clippy::too_many_arguments)]
pub fn resolve<S, O, I, Scope>(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    runtime: &WorthQueryPrimaryGraphApplicationRuntime<S>,
    admission: &WorthQueryAdmittedApplicationOperation<S, O, I, Scope>,
    transition: &str,
    node_path: &str,
    terminating: bool,
    binding: WorthQueryApplicationIdempotencyBinding,
    original: &WorthQueryApplicationCommitReceipt,
    receipt_identity: [u8; 32],
) -> Result<Option<WorkflowProgressOutcome>, WorkflowTransitionPreparationDenial>
where
    S: ApplicationSchema,
    I: Clone + Send + Sync + 'static,
{
    let [resolution] = runtime
        .inner
        .resolve_admitted_application_idempotencies(execution, admission, [binding])
        .map_err(WorkflowTransitionPreparationDenial::IdempotencyInspection)?
        .try_into()
        .expect("one native settlement key");
    let locator = runtime
        .inner
        .primary_provider
        .graph_ref()
        .layout_ref()
        .workflow()
        .transition
        .identity
        .clone();
    let receipt = match resolution.into_resolution() {
        WorthQueryApplicationIdempotencyResolution::RecoveredCommitted(receipt) => return Ok(Some(WorkflowProgressOutcome::RecoveredCommitted(receipt))),
        WorthQueryApplicationIdempotencyResolution::ProductUnpublished(owner) => return Ok(Some(WorkflowProgressOutcome::Application(WorthQueryApplicationUncommitted::ProductUnpublished(owner)))),
            WorthQueryApplicationIdempotencyResolution::ProductPreparationPending(owner) => return Ok(Some(WorkflowProgressOutcome::Application(WorthQueryApplicationUncommitted::ProductPreparationPending(owner)))),
        WorthQueryApplicationIdempotencyResolution::IntentDrift => return Ok(Some(
            WorkflowProgressOutcome::Application(WorthQueryApplicationUncommitted::Denied(
                crate::domain_computation::primary_graph::WorthQueryApplicationCommitDenial::idempotency_intent_drift())))),
        WorthQueryApplicationIdempotencyResolution::ReleasedOriginal(_) => return Ok(Some(WorkflowProgressOutcome::Application(WorthQueryApplicationUncommitted::Denied(crate::domain_computation::primary_graph::WorthQueryApplicationCommitDenial::original_effect_released())))),
            WorthQueryApplicationIdempotencyResolution::Unseen => {
            publication::transition_entity_in_receipt(original, transition, &locator)
                .map(|_| original.clone())
        }
    };
    Ok(receipt.map(|receipt| {
        runtime
            .inner
            .primary_provider
            .graph_ref()
            .with_runtime(execution, |relational| {
                publication::project(
                    execution,
                    relational,
                    receipt,
                    transition.to_owned(),
                    locator,
                    node_path.to_owned(),
                    terminating,
                    None,
                    None,
                    Some(receipt_identity),
                    true,
                )
            })
    }))
}
