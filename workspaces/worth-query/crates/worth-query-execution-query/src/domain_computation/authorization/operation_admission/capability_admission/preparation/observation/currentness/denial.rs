//! Named currentness denials shared by the observation steps.

use worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationDenialKind;
use worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationRefusalKind as AuthorizationRefusal;
use worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationDenial;

pub fn stale_principal(subject: impl Into<String>) -> WorthQueryOperationAuthorizationDenial {
    authorization_denial(
        WorthQueryOperationAuthorizationDenialKind::Refused(AuthorizationRefusal::StalePrincipal),
        subject,
    )
}

pub fn projection_rejected(subject: impl Into<String>) -> WorthQueryOperationAuthorizationDenial {
    authorization_denial(
        WorthQueryOperationAuthorizationDenialKind::Refused(
            AuthorizationRefusal::CapabilityProjectionRejected,
        ),
        subject,
    )
}

pub fn authorization_denial(
    kind: WorthQueryOperationAuthorizationDenialKind,
    subject: impl Into<String>,
) -> WorthQueryOperationAuthorizationDenial {
    WorthQueryOperationAuthorizationDenial::new(kind, subject)
}
