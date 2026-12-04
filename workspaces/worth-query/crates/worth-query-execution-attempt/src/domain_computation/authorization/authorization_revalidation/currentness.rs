use super::*;
use worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationDenialKind;
use worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationRefusalKind as AuthorizationRefusal;
use worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationDenial;

pub fn foreign_runtime() -> WorthQueryOperationAuthorizationDenial {
    WorthQueryOperationAuthorizationDenial::new(
        WorthQueryOperationAuthorizationDenialKind::Refused(AuthorizationRefusal::ForeignRuntime),
        "application-authorization",
    )
}

pub fn inconsistent_authorization() -> WorthQueryOperationAuthorizationDenial {
    WorthQueryOperationAuthorizationDenial::new(
        WorthQueryOperationAuthorizationDenialKind::Refused(
            AuthorizationRefusal::InconsistentDecision,
        ),
        "application-authorization",
    )
}

pub fn stale_authorization() -> WorthQueryOperationAuthorizationDenial {
    WorthQueryOperationAuthorizationDenial::new(
        WorthQueryOperationAuthorizationDenialKind::Refused(
            AuthorizationRefusal::StaleAuthorization,
        ),
        "application-authorization",
    )
}

pub fn stale_principal() -> WorthQueryOperationAuthorizationDenial {
    WorthQueryOperationAuthorizationDenial::new(
        WorthQueryOperationAuthorizationDenialKind::Refused(AuthorizationRefusal::StalePrincipal),
        "application-authorization",
    )
}

pub fn validate_retained_currentness(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    authorization: &WorthQueryRetainedAuthorizationDecisionFacts,
    runtime: &worth_relational::facade::runtime::RelationalRuntime,
    snapshot: &worth_relational::facade::snapshots::SnapshotHandle,
    bridge: &worth_runtime_bridge::facade::BridgeAuthorizationRuntime,
) -> Result<(), WorthQueryOperationAuthorizationDenial> {
    authorization
        .validate_currentness_in(execution, runtime, snapshot, bridge)
        .map_err(|kind| {
            WorthQueryOperationAuthorizationDenial::new(kind, "application-authorization")
        })
}

pub fn validate_observed_currentness(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    authorization: &WorthQueryObservedCommitBasis,
    runtime: &worth_relational::facade::runtime::RelationalRuntime,
    snapshot: &worth_relational::facade::snapshots::SnapshotHandle,
    bridge: &worth_runtime_bridge::facade::BridgeAuthorizationRuntime,
) -> Result<(), WorthQueryOperationAuthorizationDenial> {
    if !authorization
        .principal_remains_current_in(execution, runtime, snapshot)
        .map_err(|kind| {
            WorthQueryOperationAuthorizationDenial::new(kind, "principal currentness")
        })?
    {
        return Err(stale_principal());
    }
    authorization
        .decisions_remain_current_in(execution, runtime, snapshot, bridge)
        .map_err(|kind| {
            WorthQueryOperationAuthorizationDenial::new(kind, "authorization currentness")
        })?
        .then_some(())
        .ok_or_else(stale_authorization)
}
