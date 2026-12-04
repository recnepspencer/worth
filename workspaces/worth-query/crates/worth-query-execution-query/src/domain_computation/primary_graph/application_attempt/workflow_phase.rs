//! Foreign workflow advancements are denied at their first adapter boundary.
use crate::domain_computation::authorization::WorthQueryOperationAuthorizationRefusalKind;
use worth_execution::ExecutionRequest;
use worth_query_execution_runtime::facade::ports::AdvancementPhaseInternalPort as _;
use worth_query_execution_runtime::facade::request_execution::WorthQueryForeignAdvancementPhase;
use {
    crate::domain_computation::primary_graph::{
        WorthQueryAdvancementDenialCommitExt as _, WorthQueryApplicationAttemptDenial,
        WorthQueryApplicationAttemptDenialKind, WorthQueryApplicationIdempotencyResolutionDenial,
        WorthQueryApplicationUncommitted, WorthQueryOperationAuthorizationDenial,
        WorthQueryOperationAuthorizationDenialKind, WorthQueryPrimaryGraphApplicationRuntime,
    },
    worth_query_execution_contracts::facade::WorthQueryAdvancementDenial,
    worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase,
};

pub(super) fn request<'scope, Schema, Denial>(
    phase: &WorthQueryAdvancementPhase<'scope>,
    runtime: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    denial: impl FnOnce(WorthQueryForeignAdvancementPhase) -> Denial,
) -> Result<ExecutionRequest<'scope, 'scope>, Denial> {
    phase
        .execution_request_for(&runtime.runtime.product_runtime)
        .map_err(denial)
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
