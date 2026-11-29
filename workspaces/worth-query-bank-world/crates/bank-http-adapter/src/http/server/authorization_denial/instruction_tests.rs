//! A lapse is cleared by the request, a refusal by nothing it can change.

use bank_server::WorthQueryOperationAuthorizationDenialKind;

use super::super::super::protocol::{BankHttpDenialKind as Kind, BankHttpNextAction as Next};
use super::authorization_denial;

#[test]
fn a_lapse_names_the_action_that_clears_it() {
    for (lapse, kind, next) in [
        (
            WorthQueryOperationAuthorizationDenialKind::Stopped(Err(worth_query_host::facade::primary_graph::WorthQueryProviderSessionControlStopKind::Cancelled)),
            Kind::Cancelled,
            Next::Retry,
        ),
        (
            WorthQueryOperationAuthorizationDenialKind::Stopped(Err(worth_query_host::facade::primary_graph::WorthQueryProviderSessionControlStopKind::TimedOut)),
            Kind::DeadlineExceeded,
            Next::Retry,
        ),
        (
            WorthQueryOperationAuthorizationDenialKind::Refused(worth_query_host::facade::primary_graph::WorthQueryOperationAuthorizationRefusalKind::ExpiredAuthentication),
            Kind::Unauthenticated,
            Next::Authenticate,
        ),
    ] {
        let denial = authorization_denial(lapse);
        assert_eq!((denial.kind, denial.next_action), (kind, next), "{lapse:?}");
    }
    assert_eq!(
        authorization_denial(WorthQueryOperationAuthorizationDenialKind::Refused(worth_query_host::facade::primary_graph::WorthQueryOperationAuthorizationRefusalKind::PermissionDenied)).next_action,
        Next::None
    );
}

#[test]
fn capacity_is_retried_but_spent_identity_asks_for_the_operator() {
    for capacity in [
        WorthQueryOperationAuthorizationDenialKind::Refused(worth_query_host::facade::primary_graph::WorthQueryOperationAuthorizationRefusalKind::ActiveSnapshotCapacityExhausted {
            maximum_active_snapshots: 4,
        }),
        WorthQueryOperationAuthorizationDenialKind::Refused(worth_query_host::facade::primary_graph::WorthQueryOperationAuthorizationRefusalKind::RetentionCapacityExhausted),
    ] {
        let denial = authorization_denial(capacity);
        assert_eq!(
            (denial.kind, denial.next_action),
            (Kind::Unavailable, Next::Retry),
            "{capacity:?}"
        );
    }
    for identity in [
        WorthQueryOperationAuthorizationDenialKind::Refused(worth_query_host::facade::primary_graph::WorthQueryOperationAuthorizationRefusalKind::SnapshotIdentityExhausted),
        WorthQueryOperationAuthorizationDenialKind::Refused(worth_query_host::facade::primary_graph::WorthQueryOperationAuthorizationRefusalKind::RetentionIdentityExhausted),
        WorthQueryOperationAuthorizationDenialKind::Refused(worth_query_host::facade::primary_graph::WorthQueryOperationAuthorizationRefusalKind::AdmissionIdentityExhausted),
    ] {
        let denial = authorization_denial(identity);
        assert_eq!(
            (denial.kind, denial.next_action),
            (Kind::Unavailable, Next::ContactOperator),
            "{identity:?}"
        );
    }
}

#[test]
fn an_uninstalled_policy_requires_operator_repair() {
    let denial = authorization_denial(WorthQueryOperationAuthorizationDenialKind::Refused(worth_query_host::facade::primary_graph::WorthQueryOperationAuthorizationRefusalKind::PolicyNotInstalled));
    assert_eq!(
        (denial.kind, denial.next_action),
        (Kind::Unavailable, Next::ContactOperator)
    );
}

#[test]
fn an_authorization_read_stop_keeps_its_http_disposition() {
    use worth_query_host::facade::primary_graph::RelationalExecutionDenialCause as Cause;
    for (cause, kind, next) in [
        (Cause::Cancelled, Kind::Cancelled, Next::Retry),
        (Cause::DeadlineElapsed, Kind::DeadlineExceeded, Next::Retry),
        (
            Cause::WorkExhausted,
            Kind::ResourceExhausted,
            Next::NarrowRequest,
        ),
        (
            Cause::DeclaredMemoryExhausted {
                requested: 7,
                admitted: 3,
            },
            Kind::ResourceExhausted,
            Next::NarrowRequest,
        ),
        (
            Cause::NoActiveExecutionScope,
            Kind::InternalDenied,
            Next::ContactOperator,
        ),
        (
            Cause::WorkerFailed,
            Kind::InternalDenied,
            Next::ContactOperator,
        ),
        (Cause::NestedStopped, Kind::Unavailable, Next::Retry),
        (
            Cause::UncheckedCustomKernel,
            Kind::InternalDenied,
            Next::ContactOperator,
        ),
        (
            Cause::EquivalenceContractUnavailable,
            Kind::InternalDenied,
            Next::ContactOperator,
        ),
        (
            Cause::AccountingUnavailable,
            Kind::InternalDenied,
            Next::ContactOperator,
        ),
        (
            Cause::ExpectedIdentitiesNotCanonical,
            Kind::InternalDenied,
            Next::ContactOperator,
        ),
    ] {
        assert_eq!(
            super::super::relational_execution_denial::denial(cause),
            super::BankHttpDenial::new(kind, next)
        );
    }
}

#[test]
fn recorded_actor_refusals_distinguish_permission_source_and_capacity() {
    for (cause, kind, next) in [
        (
            WorthQueryOperationAuthorizationDenialKind::Refused(worth_query_host::facade::primary_graph::WorthQueryOperationAuthorizationRefusalKind::WorkflowActorContextRequired),
            Kind::PermissionDenied,
            Next::None,
        ),
        (
            WorthQueryOperationAuthorizationDenialKind::Refused(worth_query_host::facade::primary_graph::WorthQueryOperationAuthorizationRefusalKind::WorkflowActorAbsent),
            Kind::PermissionDenied,
            Next::None,
        ),
        (
            WorthQueryOperationAuthorizationDenialKind::Refused(worth_query_host::facade::primary_graph::WorthQueryOperationAuthorizationRefusalKind::WorkflowActorComparisonMismatch),
            Kind::PermissionDenied,
            Next::None,
        ),
        (
            WorthQueryOperationAuthorizationDenialKind::Refused(worth_query_host::facade::primary_graph::WorthQueryOperationAuthorizationRefusalKind::WorkflowActorSourceInvalid),
            Kind::InternalDenied,
            Next::ContactOperator,
        ),
        (
            WorthQueryOperationAuthorizationDenialKind::Refused(worth_query_host::facade::primary_graph::WorthQueryOperationAuthorizationRefusalKind::WorkflowActorEvidenceUnavailable),
            Kind::Unavailable,
            Next::Retry,
        ),
    ] {
        let denial = authorization_denial(cause);
        assert_eq!((denial.kind, denial.next_action), (kind, next));
    }
}

#[test]
fn stale_incarnation_requires_fresh_authorization_and_provider_capabilities() {
    use worth_query_host::facade::primary_graph::WorthQueryProviderSessionDenialKind as Session;
    for cause in [
        WorthQueryOperationAuthorizationDenialKind::Refused(worth_query_host::facade::primary_graph::WorthQueryOperationAuthorizationRefusalKind::StaleIncarnation),
        WorthQueryOperationAuthorizationDenialKind::Stopped(Ok(Session::StaleIncarnation)),
    ] {
        let denial = authorization_denial(cause);
        assert_eq!(
            (denial.kind, denial.next_action),
            (Kind::Stale, Next::Refresh)
        );
    }
}
