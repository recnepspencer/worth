//! Foreign workflow advancements are denied at their first adapter boundary.
use crate::domain_computation::primary_graph::{
    WorthQueryAdvancementDenialCommitExt as _, WorthQueryApplicationUncommitted,
    WorthQueryPrimaryGraphApplicationRuntime,
};
use worth_execution::ExecutionRequest;
use worth_query_execution_contracts::facade::WorthQueryAdvancementDenial;
use worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationRefusalKind;
use worth_query_execution_contracts::facade::{
    WorthQueryApplicationAttemptDenialKind, WorthQueryOperationAuthorizationDenialKind,
};
use worth_query_execution_runtime::facade::request_execution::phase_custody::execution_request_for;

use worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase;
use worth_query_execution_contracts::facade::WorthQueryForeignAdvancementPhase;
use worth_query_execution_contracts::facade::{WorthQueryApplicationAttemptDenial, WorthQueryOperationAuthorizationDenial};
use worth_query_execution_runtime::facade::WorthQueryApplicationIdempotencyResolutionDenial;

pub(super) fn request<'scope, Schema, Denial>(
    phase: &WorthQueryAdvancementPhase<'scope>,
    runtime: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    denial: impl FnOnce(WorthQueryForeignAdvancementPhase) -> Denial,
) -> Result<ExecutionRequest<'scope, 'scope>, Denial> {
    execution_request_for(phase, &runtime.product_runtime).map_err(denial)
}

pub(super) fn commit_denial(
    cause: WorthQueryForeignAdvancementPhase,
) -> WorthQueryApplicationUncommitted {
    WorthQueryAdvancementDenial::from(cause).into_uncommitted()
}

pub(super) fn preparation_denial(
    _: WorthQueryForeignAdvancementPhase,
) -> WorthQueryApplicationAttemptDenial {
    WorthQueryApplicationAttemptDenial::new(
        WorthQueryApplicationAttemptDenialKind::ForeignPhase,
        "workflow-phase",
    )
}

pub(super) fn replay_denial(
    _: WorthQueryForeignAdvancementPhase,
) -> WorthQueryApplicationIdempotencyResolutionDenial {
    WorthQueryApplicationIdempotencyResolutionDenial::from_authorization(
        WorthQueryOperationAuthorizationDenial::new(
            WorthQueryOperationAuthorizationDenialKind::Refused(
                WorthQueryOperationAuthorizationRefusalKind::ForeignPhase,
            ),
            "workflow-phase",
        ),
    )
}
