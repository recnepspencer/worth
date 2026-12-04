//! Admission that keeps the operation outcome even if the request stops afterward.
use super::{RecoverableOperation, Recovery};
use crate::domain_computation::primary_graph::WorthQueryPrimaryGraphApplicationRuntime;
use worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope;
use worth_query_execution_contracts::facade::WorthQueryAdvancementDenial;
use worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase;
use worth_query_installation::facade::ApplicationSchema;

pub(in crate::domain_computation::primary_graph::product_operation) fn advance_retaining<
    Schema,
    Op,
    Output,
>(
    runtime: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    recovery: Recovery<Op>,
    request: &WorthQueryRequestScope,
    advance: impl for<'scope> FnOnce(WorthQueryAdvancementPhase<'scope>, Recovery<Op>) -> Output,
    refused: impl FnOnce(WorthQueryAdvancementDenial, Recovery<Op>) -> Output,
) -> Output
where
    Schema: ApplicationSchema,
    Op: RecoverableOperation,
{
    let mut retained = Some(recovery);
    let mut attempted = None;
    let result = runtime.with_application_advancement(request, |phase| {
        attempted = Some(advance(
            phase,
            retained.take().expect("one admitted recovery"),
        ));
    });
    if let Some(outcome) = attempted {
        return outcome;
    }
    match result {
        Ok(()) => unreachable!("advancement invokes its callback"),
        Err(cause) => refused(cause, retained.expect("refusal precedes admission")),
    }
}
