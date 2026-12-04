//! pretransaction commit failure is proved aborted and applies nothing.
use crate::domain_computation::primary_graph::tests::application_attempt::terminal_failures::*;
use worth_query_execution::facade::primary_graph::CommitPlan;

#[test]
fn pretransaction_commit_failure_is_proved_aborted_and_applies_nothing() {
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
    let rejected = world
        .application
        .with_host_advancement(|phase| {
            admitted_program(
                &phase,
                &world,
                &principal,
                &account,
                &request,
                "atomic-replacement",
            )
        })
        .expect("the fixture read owns its installed host call");

    world.faults.reject_next_commit_before_transaction();
    assert!(matches!(
        world.application.compare_and_commit(
            rejected,
            CommitPlan::ordinary(idempotency(20, 20)),
            worth_execution::ExecutionAllocationPolicy::SystemAllocation,
        ),
        WorthQueryApplicationCommitOutcome::Aborted
    ));
    let _still_open = world
        .application
        .with_host_advancement(|phase| {
            resolved_account(
                &(phase).test_host_request_for_test(),
                &world,
                "open",
                &live_scope(),
            )
        })
        .expect("the fixture read owns its installed host call");

    let retry = world
        .application
        .with_host_advancement(|phase| {
            admitted_program(
                &phase,
                &world,
                &principal,
                &account,
                &request,
                "atomic-replacement",
            )
        })
        .expect("the fixture read owns its installed host call");
    assert!(matches!(
        world.application.compare_and_commit(
            retry,
            CommitPlan::ordinary(idempotency(20, 20)),
            worth_execution::ExecutionAllocationPolicy::SystemAllocation,
        ),
        WorthQueryApplicationCommitOutcome::Committed(_)
    ));
}
