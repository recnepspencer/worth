//! Retained query error wrappers keep the original content request stop.
use super::*;
use bank_server::{
    WorthQueryApplicationContinuationDenialKind, WorthQueryApplicationLiveOpenDenialKind,
};

pub(super) fn continuation(cause: WorthQueryApplicationContinuationDenialKind) -> BankHttpDenial {
    use WorthQueryApplicationContinuationDenialKind as D;
    match cause {
        D::Content(cause) => {
            crate::http::server::relational_execution_denial::denial(cause.into_execution_cause())
        }
        D::ExecutionRequest(cause) => {
            super::super::mutation_application::pending_execution_denial(cause)
        }
        D::Authorization(cause) => authorization_denial(cause),
        D::Projection(cause) => projection(cause),
        _ => super::super::operator_denial::denial(&cause),
    }
}
pub(super) fn live(cause: WorthQueryApplicationLiveOpenDenialKind) -> BankHttpDenial {
    use WorthQueryApplicationLiveOpenDenialKind as D;
    match cause {
        D::Content(cause) => {
            crate::http::server::relational_execution_denial::denial(cause.into_execution_cause())
        }
        D::AuthorizationDenied(cause) => authorization_denial(cause),
        D::Admission(cause) => admission(cause),
        _ => super::super::operator_denial::denial(&cause),
    }
}
