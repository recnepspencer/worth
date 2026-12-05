//! Refusal evidence for an active capability refresh.
pub use super::*;
use worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationDenialKind;
use worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationRefusalKind as AuthorizationRefusal;
use worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationDenial;
pub fn inconsistent_refresh(
    refresh: &WorthQueryCapabilityRefresh<'_>,
) -> WorthQueryOperationAuthorizationDenial {
    denial(
        WorthQueryOperationAuthorizationDenialKind::Refused(
            AuthorizationRefusal::InconsistentDecision,
        ),
        refresh.installed.contract().name(),
    )
}

pub fn denial(
    kind: WorthQueryOperationAuthorizationDenialKind,
    subject: impl Into<String>,
) -> WorthQueryOperationAuthorizationDenial {
    WorthQueryOperationAuthorizationDenial::new(kind, subject)
}
