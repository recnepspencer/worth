//! The retained request authority exposes execution causes without changing ordinary authorization.

pub fn authority_execution(
    kind: worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationDenialKind,
) -> Option<
    Result<
        crate::domain_computation::WorthQueryProviderSessionDenialKind,
        crate::domain_computation::WorthQueryProviderSessionControlStopKind,
    >,
> {
    match kind {
        worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationDenialKind::Stopped(stop) => Some(stop),
        worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationDenialKind::Refused(_) => None,
    }
}
