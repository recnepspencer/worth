//! A later-resolved identity cannot enter an earlier read basis or contact its value provider.
use worth_query_execution::facade::primary_graph::CommitPlan;
use worth_query_declaration::facade::application_schema::fragment::select_field;
use crate::domain_computation::primary_graph::tests::application_attempt::touched_graph_closure::*;
use worth_query_execution::court_doors_for_test::domain_computation::primary_graph::application_attempt::observation::take_native_field_contacts;

#[test]
fn stale_identity_is_refused_before_counted_native_field_provider_work() {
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
    let other = world
        .application
        .with_host_advancement(|phase| {
            resolved_account(
                &(phase).test_host_request_for_test(),
                &world,
                "unrelated",
                &request,
            )
        })
        .expect("the fixture read owns its installed host call");
    let operation = world
        .application
        .installed_schema()
        .installed_operation(TouchAccountOperation::reference())
        .unwrap();
    let admission = world
        .application
        .with_host_advancement(|phase| {
            world
                .selected_product(&(phase).test_host_request_for_test())
                .authorize_operation(
                    &phase,
                    &principal,
                    &other,
                    &operation,
                    Default::default(),
                    &request,
                )
                .unwrap()
        })
        .expect("the fixture read owns its installed host call");
    let (_, projection, _) = world
        .application
        .with_host_advancement(|phase| {
            world
                .invariant
                .project_admitted_operation(
                    &phase,
                    &admission,
                    |reader, _| {
                        reader
                            .resolve_entity(select_field::<_, _, _, String, _, _>(worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::ExecutionRecords, worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::Account, worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::AccountPolicy, "AccountStatus"), "open".to_owned())
                            .unwrap();
                    },
                    AllocationPolicy::SystemAllocation,
                )
                .unwrap()
                .into_parts()
        })
        .expect("the fixture read owns its installed host call");
    let mutation = world
        .application
        .with_host_advancement(|phase| {
            worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::application_attempt::program_fixture::admitted_program(
                &phase, &world, &principal, &account, &request, "changed",
            )
        })
        .expect("the fixture read owns its installed host call");
    assert!(matches!(
        world.application.compare_and_commit(
mutation,
CommitPlan::ordinary(worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::application_attempt::idempotency(21, 21)),
AllocationPolicy::SystemAllocation,
),
        worth_query_execution::facade::domain_computation::WorthQueryApplicationCommitOutcome::Committed(_)
    ));
    let newer = world
        .application
        .with_host_advancement(|phase| {
            resolved_account(
                &(phase).test_host_request_for_test(),
                &world,
                "changed",
                &request,
            )
        })
        .expect("the fixture read owns its installed host call");
    let denial = world
        .application
        .with_host_advancement(|phase| {
            let mut attempt = world
                .application
                .begin_projected_application_read_attempt(
                    &phase,
                    admission,
                    projection,
                    AllocationPolicy::SystemAllocation,
                )
                .unwrap();
            take_native_field_contacts();
            let host_custody = phase.test_host_request_for_test();
            attempt
                .observe_field(
                    &host_custody.borrowed_request_for_test(),
                    &other,
                    select_field::<_, _, _, String, _, _>(worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::ExecutionRecords, worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::Account, worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::AccountPolicy, "AccountStatus"),
                )
                .unwrap();
            assert_eq!(
                take_native_field_contacts(),
                1,
                "a current identity really contacts the native value provider"
            );
            attempt
                .observe_field(
                    &host_custody.borrowed_request_for_test(),
                    &newer,
                    select_field::<_, _, _, String, _, _>(worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::ExecutionRecords, worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::Account, worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::AccountPolicy, "AccountStatus"),
                )
                .unwrap_err()
        })
        .expect("the fixture read owns its installed host call");
    assert_eq!(
        denial.kind(),
        WorthQueryApplicationAttemptDenialKind::StaleEntityIdentity
    );
    assert_eq!(
        take_native_field_contacts(),
        0,
        "stale identity refusal precedes native field-provider work"
    );
}
