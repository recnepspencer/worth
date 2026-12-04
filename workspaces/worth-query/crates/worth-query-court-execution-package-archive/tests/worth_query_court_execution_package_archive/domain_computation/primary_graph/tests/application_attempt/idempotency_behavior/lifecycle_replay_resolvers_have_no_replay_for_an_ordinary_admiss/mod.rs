//! lifecycle replay resolvers have no replay for an ordinary admission.
use crate::domain_computation::primary_graph::tests::application_attempt::idempotency_behavior::*;
use worth_query_declaration::facade::application_schema::fragment::select_field;
use worth_query_execution::facade::primary_graph::CommitPlan;

#[test]
fn lifecycle_replay_resolvers_have_no_replay_for_an_ordinary_admission() {
    let world = installed_authorization_world(
        true,
        worth_query_admission::facade::authenticated_principal::WorthQueryAdmissionClock::system(),
    );
    let request = live_scope();
    let principal = world
        .application
        .with_host_advancement(|phase| {
            authenticated_principal(&(phase).test_host_request_for_test(), &world, &request)
        })
        .expect("the fixture read owns its installed host call");
    let account = world
        .application
        .with_host_advancement(|phase| {
            resolved_account(
                &(phase).test_host_request_for_test(),
                &world,
                "open",
                &request,
            )
        })
        .expect("the fixture read owns its installed host call");
    let first = world
        .application
        .with_host_advancement(|phase| {
            admitted_program(&phase, &world, &principal, &account, &request, "lifecycle")
        })
        .expect("the fixture read owns its installed host call");
    assert!(matches!(
        world.application.compare_and_commit(
            first,
            CommitPlan::ordinary(idempotency(12, 12)),
            ExecutionAllocationPolicy::SystemAllocation,
        ),
        WorthQueryApplicationCommitOutcome::Committed(_)
    ));

    // The same key already committed, but an ordinary admission holds no
    // lifecycle binding, so no lifecycle resolver may replay or panic on it.
    let account = world
        .application
        .with_host_advancement(|phase| {
            resolved_account(
                &(phase).test_host_request_for_test(),
                &world,
                "lifecycle",
                &request,
            )
        })
        .expect("the fixture read owns its installed host call");
    let operation = world
        .application
        .installed_schema()
        .installed_operation(MultiTouchOperation::reference())
        .unwrap();
    let mut admission = world
        .application
        .with_host_advancement(|phase| {
            world
                .selected_product(&(phase).test_host_request_for_test())
                .authorize_operation(
                    &phase,
                    &principal,
                    &account,
                    &operation,
                    Default::default(),
                    &request,
                )
                .unwrap()
        })
        .expect("the fixture read owns its installed host call");
    let application = &world.application;
    world
        .application
        .with_host_advancement(|phase| {
            assert!(matches!(
                application.resolve_admitted_governance_replay::<worth_query_execution::facade::primary_graph::governance::ElevationClose, _, _, _>(
                    &phase,
                    &mut admission,
                    idempotency(12, 12)
                ),
                Ok(None)
            ))
        })
        .expect("the fixture read owns its installed host call");
    world
        .application
        .with_host_advancement(|phase| {
            assert!(matches!(
                application.resolve_admitted_governance_replay::<worth_query_execution::facade::primary_graph::governance::ElevationApproval, _, _, _>(
                    &phase,
                    &mut admission,
                    idempotency(12, 12)
                ),
                Ok(None)
            ))
        })
        .expect("the fixture read owns its installed host call");
    world
        .application
        .with_host_advancement(|phase| {
            assert!(matches!(
                application.resolve_admitted_governance_replay::<worth_query_execution::facade::primary_graph::governance::MandatoryReview, _, _, _>(
                    &phase,
                    &mut admission,
                    idempotency(12, 12)
                ),
                Ok(None)
            ))
        })
        .expect("the fixture read owns its installed host call");

    // Nor can an ordinary admission materialize a lifecycle program: each
    // lane refuses it with the typed transition denial before any effect.
    let ordinary_reads = || {
        world
            .application
            .with_host_advancement(|phase| {
                let operation = application
                    .installed_schema()
                    .installed_operation(worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::schema_types::TouchAccountOperation::reference())
                    .unwrap();
                let admission = world
                    .selected_product(&(phase).test_host_request_for_test())
                    .authorize_operation(
                        &phase,
                        &principal,
                        &account,
                        &operation,
                        Default::default(),
                        &request,
                    )
                    .unwrap();
                let (_, projection, _) = world
                    .invariant
                    .project_admitted_operation(
                        &phase,
                        &admission,
                        |reader, projected| {
                            reader
                                .require_decision_field(
                                    projected,
                                    select_field::<_, _, _, String, _, _>(worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::schema_types::ExecutionRecords, worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::schema_types::Account, worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::schema_types::AccountPolicy, "AccountStatus"),
                                )
                                .unwrap();
                        },
                        worth_execution::ExecutionAllocationPolicy::SystemAllocation,
                    )
                    .unwrap()
                    .into_parts();
                application
                    .begin_projected_application_read_attempt(
                        &phase,
                        admission,
                        projection,
                        worth_execution::ExecutionAllocationPolicy::SystemAllocation,
                    )
                    .unwrap()
                    .complete_projected_dependencies(
                        &phase,
                        ExecutionAllocationPolicy::SystemAllocation,
                    )
                    .unwrap()
            })
            .expect("the fixture invocation owns its installed host call")
    };
    let denials = [
        ordinary_reads()
            .materialize_elevation_request_program()
            .err(),
        ordinary_reads()
            .materialize_elevation_approval_program()
            .err(),
        ordinary_reads().materialize_elevation_close_program().err(),
        ordinary_reads()
            .materialize_mandatory_review_program()
            .err(),
    ];
    for denial in denials {
        assert_eq!(
            denial.map(|denial| denial.kind()),
            Some(WorthQueryApplicationAttemptDenialKind::ElevationTransitionRequired)
        );
    }
}
