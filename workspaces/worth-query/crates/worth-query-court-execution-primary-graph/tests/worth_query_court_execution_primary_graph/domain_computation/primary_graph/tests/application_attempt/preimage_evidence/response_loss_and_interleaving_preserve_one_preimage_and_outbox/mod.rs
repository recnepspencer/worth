//! Response loss and interleaving preserve the original outbox and authority.
use crate::domain_computation::primary_graph::tests::application_attempt::preimage_evidence::*;
use worth_query_execution::facade::primary_graph::CommitPlan;

#[test]
fn response_loss_and_interleaving_preserve_the_original_outbox() {
    let host_request = worth_query_testkit_execution_primary_graph_application_attempt_2::test_request_policy::serial_request();
    let request_execution = &worth_execution::ExecutionRequest::serial(&host_request);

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
    let unrelated = world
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
    let selected = world
        .application
        .product_runtime()
        .admit_product_branch_for_test(
            world
                .application
                .product_runtime()
                .default_branch_for_test(),
        )
        .unwrap();
    let commit_count = || {
        (*(*(*world.application.runtime_for_test()).primary_provider_for_test()).graph_for_test())
            .with_runtime(request_execution, |runtime| {
                runtime.history().immutable_commit_count()
            })
    };
    let baseline = commit_count();
    let first = world
        .application
        .with_host_advancement(|phase| {
            retained_status_program(
                &(phase).test_host_request_for_test(),
                &world,
                &principal,
                &account,
                &request,
                "frozen",
                RetentionMutationBreadth::Narrow,
            )
        })
        .expect("the fixture read owns its installed host call");
    let retry = world
        .application
        .with_host_advancement(|phase| {
            retained_status_program(
                &(phase).test_host_request_for_test(),
                &world,
                &principal,
                &account,
                &request,
                "frozen",
                RetentionMutationBreadth::Narrow,
            )
        })
        .expect("the fixture read owns its installed host call");
    let interleaved = world
        .application
        .with_host_advancement(|phase| {
            retained_status_program(
                &(phase).test_host_request_for_test(),
                &world,
                &principal,
                &unrelated,
                &request,
                "changed-between",
                RetentionMutationBreadth::Narrow,
            )
        })
        .expect("the fixture read owns its installed host call");

    let readmitted_interleave = world
        .application
        .with_host_advancement(|phase| {
            retained_status_program(
                &(phase).test_host_request_for_test(),
                &world,
                &principal,
                &unrelated,
                &request,
                "changed-between",
                RetentionMutationBreadth::Narrow,
            )
        })
        .expect("the fixture read owns its installed host call");

    world.faults.lose_next_commit_response();
    let outcome = world.application.compare_and_commit(
        first,
        CommitPlan::ordinary(idempotency(81, 82)),
        worth_execution::ExecutionAllocationPolicy::SystemAllocation,
    );
    let WorthQueryApplicationCommitOutcome::Committed(original) = outcome else {
        panic!("response-loss recovery must return the authoritative commit: {outcome:?}");
    };
    let after_original = world
        .application
        .product_runtime()
        .admit_product_branch_for_test(
            world
                .application
                .product_runtime()
                .default_branch_for_test(),
        )
        .unwrap();
    assert_ne!(after_original.selected_commit(), selected.selected_commit());
    assert_eq!(commit_count(), baseline + 1);
    let outcome = world.application.compare_and_commit(
        interleaved,
        CommitPlan::ordinary(idempotency(83, 84)),
        worth_execution::ExecutionAllocationPolicy::SystemAllocation,
    );
    let WorthQueryApplicationCommitOutcome::Committed(interleave_receipt) = outcome else {
        panic!("independent retained decision must commit: {outcome:?}");
    };
    assert_eq!(commit_count(), baseline + 2);
    assert!(!interleave_receipt.has_retained_preimage());

    assert!(matches!(
        world.application.compare_and_commit(
            readmitted_interleave,
            CommitPlan::ordinary(idempotency(83, 84)),
            worth_execution::ExecutionAllocationPolicy::SystemAllocation,
        ),
        WorthQueryApplicationCommitOutcome::RecoveredCommitted(_)
    ));
    assert_eq!(commit_count(), baseline + 2);
    let WorthQueryApplicationCommitOutcome::RecoveredCommitted(recovered) =
        world.application.compare_and_commit(
            retry,
            CommitPlan::ordinary(idempotency(81, 82)),
            worth_execution::ExecutionAllocationPolicy::SystemAllocation,
        )
    else {
        panic!("later equivalent resolution must reopen the original evidence");
    };

    worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::recorded_receipt::assert_original(
        &recovered, &original,
    );
    assert!(!original.has_retained_preimage());
    assert_eq!(original.terminal().attempt_resources_released(), Some(true));
    // Inspect the performed source's custody independently of the recovered receipt.
    assert!(recovered.world_journal_position().is_none());
    assert!(recovered.dispatch_outbox().is_some());
    assert_eq!(
        world.application.provider_session_resource_count_for_test(),
        0
    );
    assert_eq!(commit_count(), baseline + 2);
    let commit = original.commit_reference().clone();
    let owner_evidence = world
        .application
        .runtime_for_test()
        .primary_provider_for_test()
        .observe_completed_application_for_test(&commit)
        .expect("the actual performed source still owns its original evidence");
    assert!(owner_evidence
        .commit_evidence()
        .retained_preimage_for_test()
        .is_none());
    let original_meaning = owner_evidence
        .commit_evidence()
        .original_authority_for_test()
        .clone();
    drop(owner_evidence);
    drop(original);
    drop(recovered);
    let occurrence = (*(*world.application.runtime_for_test()).primary_provider_for_test())
        .observe_completed_application_for_test(&commit)
        .expect("response loss and receipt disposal preserve the performed source");
    assert_eq!(
        occurrence.commit_evidence().original_authority_for_test(),
        &original_meaning
    );
    assert!(occurrence
        .commit_evidence()
        .retained_preimage_for_test()
        .is_none());
}
