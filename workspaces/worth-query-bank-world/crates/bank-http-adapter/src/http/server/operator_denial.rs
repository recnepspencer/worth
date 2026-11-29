//! Projects disclosed platform reports onto the Bank denial wire contract.
use worth_query_host::facade::{
    DenialClass, DiagnosticDetail, Disposition, OperatorReport, Reportable, RetryHint,
};

use crate::{BankHttpDenial, BankHttpDenialKind as Kind, BankHttpNextAction as Next};

pub(super) fn denial(cause: &dyn Reportable) -> BankHttpDenial {
    project(&cause.to_operator_report(DiagnosticDetail::Redacted))
}

fn project(report: &OperatorReport) -> BankHttpDenial {
    let class = report.denial_class();
    let disposition = report.disposition();
    let kind = match class {
        DenialClass::InvalidInput | DenialClass::Invariant | DenialClass::RelationLaw => {
            Kind::MalformedRequest
        }
        DenialClass::NotFound => Kind::NotFound,
        DenialClass::Conflict => Kind::Stale,
        DenialClass::Authorization
            if disposition == Disposition::Retry(RetryHint::WithFreshAuthority) =>
        {
            Kind::Unauthenticated
        }
        DenialClass::Authorization => Kind::PermissionDenied,
        DenialClass::Cancelled => Kind::Cancelled,
        DenialClass::DeadlineElapsed => Kind::DeadlineExceeded,
        DenialClass::Exhausted => Kind::ResourceExhausted,
        DenialClass::Unavailable | DenialClass::ExternalEffect => Kind::Unavailable,
        _ => Kind::InternalDenied,
    };
    let next_action = match (class, disposition) {
        (_, Disposition::Retry(RetryHint::AfterBasisAdvance))
        | (DenialClass::Conflict, Disposition::Retry(RetryHint::WithFreshAuthority)) => {
            Next::Refresh
        }
        (DenialClass::Authorization, Disposition::Retry(RetryHint::WithFreshAuthority)) => {
            Next::Authenticate
        }
        (_, Disposition::Retry(_)) => Next::Retry,
        (_, Disposition::Escalate) => Next::ContactOperator,
        (DenialClass::Exhausted, _) => Next::NarrowRequest,
        (_, Disposition::CorrectInput)
        | (DenialClass::NotFound, _)
        | (
            DenialClass::InvalidInput | DenialClass::Invariant | DenialClass::RelationLaw,
            Disposition::Final,
        ) => Next::CorrectRequest,
        (DenialClass::Cancelled | DenialClass::DeadlineElapsed, Disposition::Final) => Next::Retry,
        _ => Next::None,
    };
    BankHttpDenial::new(kind, next_action)
}

use axum::http::StatusCode;

pub(super) const fn response_status(kind: Kind) -> StatusCode {
    match kind {
        Kind::MalformedRequest | Kind::UnsupportedProtocol => StatusCode::BAD_REQUEST,
        Kind::Unauthenticated => StatusCode::UNAUTHORIZED,
        Kind::PermissionDenied => StatusCode::FORBIDDEN,
        Kind::NotFound => StatusCode::NOT_FOUND,
        Kind::Cancelled | Kind::DeadlineExceeded => StatusCode::REQUEST_TIMEOUT,
        Kind::Stale => StatusCode::CONFLICT,
        Kind::ManagedCleanupRequired => StatusCode::SERVICE_UNAVAILABLE,
        Kind::OriginalEffectReleased => StatusCode::CONFLICT,
        Kind::Unavailable => StatusCode::SERVICE_UNAVAILABLE,
        Kind::ResourceExhausted | Kind::Saturated => StatusCode::TOO_MANY_REQUESTS,
        Kind::InternalDenied => StatusCode::INTERNAL_SERVER_ERROR,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use worth_query_host::facade::application_contribution::{
        WorthQueryAdvancementDenial as Advancement,
        WorthQueryManagedComputationInterruption as Interruption,
    };
    use worth_query_host::facade::application_entry::WorthQueryOperationCloseDenial as Close;
    use worth_query_host::facade::application_invariants::WorthQueryRelationWalkLimit;
    use worth_query_host::facade::primary_graph::{
        RelationalContentDenial, RelationalExecutionDenialCause as Native,
        WorthQueryApplicationOneShotDenialKind as Read,
        WorthQueryInvariantProjectionTraversalDenial as Walk,
        WorthQueryInvariantProjectionTraversalDenialKind as WalkKind,
        WorthQueryOperationAuthorizationDenial as Authorization,
        WorthQueryOperationAuthorizationDenialKind as AuthKind,
        WorthQueryOperationAuthorizationRefusalKind as Refusal,
        WorthQueryPrimaryGraphInstallationDenialKind as Installation,
    };

    #[test]
    fn report_projection_preserves_http_recovery_and_redacts_the_body() {
        let secret = "private-authorization-subject";
        let permission = Authorization::new(AuthKind::Refused(Refusal::PermissionDenied), secret);
        let stale = Read::StaleInstalledQuery;
        let contention = Installation::PatchPositionReservationContended;
        let walk = Walk::new(
            WalkKind::WalkBoundExhausted(WorthQueryRelationWalkLimit::Depth),
            secret,
        );
        let cancel = Close::Execution(Advancement::Interrupted(Interruption::Cancelled));
        let deadline = Read::Content(RelationalContentDenial::Execution(Native::DeadlineElapsed));
        let storage = Read::Content(RelationalContentDenial::HistoryNotResident);
        let close = Close::NativeObligationRetained;
        let cases: [(&dyn Reportable, u16, &str, &str, Option<RetryHint>); 8] = [
            (&permission, 403, "permission_denied", "none", None),
            (
                &stale,
                409,
                "stale",
                "refresh",
                Some(RetryHint::AfterBasisAdvance),
            ),
            (
                &contention,
                409,
                "stale",
                "retry",
                Some(RetryHint::AfterBackoff),
            ),
            (&walk, 429, "resource_exhausted", "narrow_request", None),
            (&cancel, 408, "cancelled", "retry", None),
            (&deadline, 408, "deadline_exceeded", "retry", None),
            (&storage, 503, "unavailable", "contact_operator", None),
            (
                &close,
                503,
                "unavailable",
                "retry",
                Some(RetryHint::AfterBackoff),
            ),
        ];
        for (cause, status, kind, next, retry_hint) in cases {
            let report = cause.to_operator_report(DiagnosticDetail::Redacted);
            let response = project(&report);
            assert_eq!(response_status(response.kind).as_u16(), status);
            assert_eq!(
                serde_json::to_value(response).unwrap(),
                serde_json::json!({
                    "kind": kind,
                    "next_action": next,
                })
            );
            assert_eq!(report.summary(), "Operation denied.");
            assert!(!report.to_canonical_json().contains(secret));
            let actual = match report.disposition() {
                Disposition::Retry(hint) => Some(hint),
                _ => None,
            };
            assert_eq!(actual, retry_hint);
        }
    }
    #[test]
    fn retained_close_retry_is_projected_at_the_http_boundary() {
        let cause = Close::NativeObligationRetained;
        let wire = super::super::mutation_refusal::close_denial(cause);
        assert_eq!(response_status(wire.kind).as_u16(), 503);
        assert_eq!(wire.next_action, Next::Retry);
    }

    #[test]
    fn estate_walk_refusal_reaches_the_bank_response_projector() {
        let cause = Walk::new(
            WalkKind::WalkBoundExhausted(WorthQueryRelationWalkLimit::Nodes),
            "private-relation-name",
        );
        let denial = bank_server::BankEstateProgressionDenial::CapabilityDelegationProjection(
            bank_server::BankCapabilityDelegationProjectionDenial::from(cause),
        );
        let wire = super::super::estate_denial::estate_denial(denial);
        assert_eq!(response_status(wire.kind).as_u16(), 429);
        assert_eq!(
            serde_json::to_value(wire).unwrap(),
            serde_json::json!({
                "kind": "resource_exhausted",
                "next_action": "narrow_request",
            })
        );
    }
}
