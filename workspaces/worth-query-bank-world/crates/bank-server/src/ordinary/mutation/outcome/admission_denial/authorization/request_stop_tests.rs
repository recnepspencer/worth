//! Bank adaptation retains the request's typed cause.
use super::*;
use worth_query_host::facade::primary_graph::{
    WorthQueryOperationAuthorizationDenialKind as QueryKind,
    WorthQueryOperationAuthorizationRefusalKind as AuthorizationRefusal,
    WorthQueryProviderSessionDenialKind as Session,
};
#[test]
fn authorization_request_causes_survive_bank_adaptation() {
    use worth_query_host::facade::application_contribution::{
        WorthQueryManagedComputationResourceDenial as Resource, WorthQueryMemoryLimitLevel as Level,
    };
    let resource = |denial| Session::ExecutionResource {
        denial,
        partition_identity: None,
        policy_ancestor: None,
    };
    for cause in [
        resource(Resource::NoActiveExecutionScope),
        Session::ExecutionWorkerPanicked {
            partition_identity: None,
        },
        Session::ExecutionNestedPatternStopped {
            partition_identity: None,
        },
        Session::ExecutionUncheckedCustomKernel {
            partition_identity: None,
        },
        resource(Resource::EquivalenceContractUnavailable),
        Session::ExecutionIdentitiesNotCanonical {
            partition_identity: None,
        },
        resource(Resource::WorkExhausted),
        resource(Resource::MemoryLimit {
            level: Level::Declared,
            requested: 7,
            admitted: 3,
        }),
    ] {
        let denial = BankAuthorizationDenial::from_kind(QueryKind::Stopped(Ok(cause)), 1);
        assert_eq!(
            denial.kind(),
            WorthQueryOperationAuthorizationDenialKind::Stopped(Ok(cause))
        );
        assert_eq!(denial.code(), "execution-request");
        assert_eq!(denial.contributing_cause_count(), 1);
    }
}

#[test]
fn workflow_actor_refusals_keep_their_exact_bank_cause_and_code() {
    for (cause, code) in [
        (
            AuthorizationRefusal::WorkflowActorContextRequired,
            "workflow-actor-context-required",
        ),
        (
            AuthorizationRefusal::WorkflowActorAbsent,
            "workflow-actor-absent",
        ),
        (
            AuthorizationRefusal::WorkflowActorComparisonMismatch,
            "workflow-actor-comparison-mismatch",
        ),
        (
            AuthorizationRefusal::WorkflowActorSourceInvalid,
            "workflow-actor-source-invalid",
        ),
        (
            AuthorizationRefusal::WorkflowActorEvidenceUnavailable,
            "workflow-actor-evidence-unavailable",
        ),
    ] {
        let denial = BankAuthorizationDenial::from_kind(QueryKind::Refused(cause), 3);
        assert_eq!(denial.kind(), QueryKind::Refused(cause));
        assert_eq!(denial.code(), code);
        assert_eq!(denial.contributing_cause_count(), 3);
    }
}

#[test]
fn authorization_preserves_stale_incarnation_with_its_cause_count_and_code() {
    let denial = BankAuthorizationDenial::from_kind(
        QueryKind::Refused(AuthorizationRefusal::StaleIncarnation),
        3,
    );
    assert_eq!(
        denial.kind(),
        QueryKind::Refused(AuthorizationRefusal::StaleIncarnation)
    );
    assert_eq!(denial.code(), "stale-incarnation");
    assert_eq!(denial.contributing_cause_count(), 3);
}
