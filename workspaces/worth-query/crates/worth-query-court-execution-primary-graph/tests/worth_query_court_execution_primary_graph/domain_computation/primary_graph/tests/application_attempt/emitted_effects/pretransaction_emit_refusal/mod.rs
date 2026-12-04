use crate::domain_computation::primary_graph::tests::application_attempt::emitted_effects::*;
use worth_query_execution::facade::primary_graph::CommitPlan;

#[test]
fn rejection_before_transaction_publishes_no_emit_causality() {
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
    let program = world
        .application
        .with_host_advancement(|phase| {
            admitted_program_with_emit(
                &phase,
                &world,
                &principal,
                &account,
                &request,
                "rejected",
                Some("must-not-publish"),
            )
        })
        .expect("the fixture read owns its installed host call");

    world.faults.reject_next_commit_before_transaction();
    let outcome = world.application.compare_and_commit(
        program,
        CommitPlan::ordinary(idempotency(32, 32)),
        worth_execution::ExecutionAllocationPolicy::SystemAllocation,
    );
    assert!(
        !matches!(
            outcome,
            WorthQueryApplicationCommitOutcome::Committed(_)
                | WorthQueryApplicationCommitOutcome::RecoveredCommitted(_)
        ),
        "rejected transaction claimed commit: {outcome:?}"
    );
    assert_eq!(
        (*(*world.application.runtime_for_test()).primary_provider_for_test())
            .published_application_commit_count_for_test(),
        0
    );
}
