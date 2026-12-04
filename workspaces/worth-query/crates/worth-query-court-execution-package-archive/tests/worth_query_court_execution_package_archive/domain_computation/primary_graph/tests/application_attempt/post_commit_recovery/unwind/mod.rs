use crate::domain_computation::primary_graph::tests::application_attempt::post_commit_recovery::*;
use worth_query_execution::facade::primary_graph::CommitPlan;

#[test]
fn unwind_after_performed_publication_preserves_one_exact_retriable_record() {
    let world = installed_authorization_world(
        true,
        worth_query_admission::facade::authenticated_principal::WorthQueryAdmissionClock::system(),
    );
    let selected = world
        .application
        .with_host_advancement(|phase| {
            world.selected_product(&(phase).test_host_request_for_test())
        })
        .expect("the fixture read owns its installed host call");
    let _live = (*(*world.application.runtime_for_test()).primary_provider_for_test())
        .observe_application_commit_causality_for_test(selected.product());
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
    let before = selected.product().selected_commit().clone();
    let first = world
        .application
        .with_host_advancement(|phase| {
            admitted_program_with_emit(
                &phase,
                &world,
                &principal,
                &account,
                &request,
                "post-performed-unwind",
                Some("post-performed-effect"),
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
                "post-performed-unwind",
            )
        })
        .expect("the fixture read owns its installed host call");

    world.faults.panic_next_pending_application_publication();
    let WorthQueryApplicationCommitOutcome::Committed(first_receipt) =
        world.application.compare_and_commit(
            first,
            CommitPlan::ordinary(idempotency(198, 199)),
            ExecutionAllocationPolicy::SystemAllocation,
        )
    else {
        panic!("the public commit journey must rediscover and finish the exact retained record");
    };
    assert_eq!(
        world
            .faults
            .panicked_pending_publication_consumption_count(),
        1,
        "the post-Performed unwind must occur exactly once"
    );
    assert_eq!(
        (*(*world.application.runtime_for_test()).primary_provider_for_test())
            .pending_application_publication_count_for_test(),
        0,
        "the internal exact retry must retire the recovered slot"
    );
    world
        .application
        .with_host_advancement(|phase| {
            assert_ne!(
                world
                    .selected_product(&(phase).test_host_request_for_test(),)
                    .product()
                    .selected_commit(),
                &before,
                "World must already expose the performed successor"
            )
        })
        .expect("the fixture read owns its installed host call");

    let WorthQueryApplicationCommitOutcome::RecoveredCommitted(recovered) =
        world.application.compare_and_commit(
            retry,
            CommitPlan::ordinary(idempotency(198, 199)),
            ExecutionAllocationPolicy::SystemAllocation,
        )
    else {
        panic!("the equivalent retry must recover the exact performed publication");
    };
    worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::recorded_receipt::assert_original(
        &recovered,
        &first_receipt,
    );
    assert_eq!(recovered.emitted_effect_count(), 1);
    assert_eq!(
        (*(*world.application.runtime_for_test()).primary_provider_for_test())
            .pending_application_publication_count_for_test(),
        0,
        "terminal recovery must disarm and retire the exact slot"
    );
    let owner_evidence = world
        .application
        .runtime_for_test()
        .primary_provider_for_test()
        .observe_completed_application_for_test(first_receipt.commit_reference())
        .expect("actual retained dispatch custody remains with its owner");
    let emissions = world
        .application
        .runtime_for_test()
        .primary_provider_for_test()
        .committed_application_emissions_for_test(
            owner_evidence.committed_product_publication_for_test(),
        );
    assert_eq!(emissions.len(), 1);
    assert_eq!(
        emissions[0]
            .payload_for_test::<String>()
            .map(String::as_str),
        Some("post-performed-effect")
    );
}
