//! Query-owned lookup for one admitted guarded operation.

use super::*;
use worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationRefusalKind as AuthorizationRefusal;
use worth_query_execution_runtime::facade::request_execution::phase_custody::execution_request_for;

#[doc(hidden)]
pub fn resolve_guarded_operation_custody<Schema, Operation, Input, Scope>(
phase: &worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase<'_>,
    runtime: &dyn crate::ports::ApplicationRuntimeRef<Schema>,
    admission: &WorthQueryAdmittedApplicationOperation<Schema, Operation, Input, Scope>,
    idempotency: WorthQueryApplicationIdempotencyBinding,
    transition_identity: &[u8; 32],
    completed: Option<&crate::domain_computation::primary_graph::WorthQueryApplicationCommitReceipt>,
) -> Result<
    crate::domain_computation::primary_graph::application_attempt::WorthQueryGuardedWorkflowOperationCustody,
    worth_query_execution_runtime::facade::WorthQueryApplicationIdempotencyResolutionDenial,
>
where
    Schema: ApplicationSchema,
    Input: Clone + Send + Sync + 'static,
{
    let runtime = runtime.runtime_inner();

    let phase_request = match execution_request_for(phase, &runtime.runtime.product_runtime) {
        Ok(request) => request,
        Err(_) => return Err(worth_query_execution_runtime::facade::WorthQueryApplicationIdempotencyResolutionDenial::from_authorization(worth_query_execution_runtime::facade::WorthQueryOperationAuthorizationDenial::new(worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationDenialKind::Refused(AuthorizationRefusal::ForeignPhase), "workflow-phase"))),
    };
    let execution = &phase_request;

    runtime.resolve_admitted_guarded_workflow_operation_custody(
        execution,
        admission,
        idempotency,
        transition_identity,
        completed,
    )
}
