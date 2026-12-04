use worth_query_execution::facade::primary_graph::CommitPlan;
pub use worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::world_installation::installed_authorization_world_with_resource_profile;
pub use worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::application_attempt::program_fixture::admitted_program;
pub use worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::application_attempt::program_fixture::admitted_program_on_selected;
pub use worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::application_attempt::program_fixture::admitted_program_with_emit;
pub use worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::application_attempt::authenticated_principal;
pub use worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::application_attempt::idempotency;
pub use worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::world_installation::installed_authorization_world;
pub use worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::schema_types::live_scope;
pub use worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::application_attempt::resolved_account;
pub use worth_query_execution::facade::domain_computation::WorthQueryApplicationQueryResourceProfile;
pub use worth_query_execution::facade::product::WorthQueryAdmittedChange;
pub use worth_query_execution::facade::domain_computation::WorthQueryApplicationCommitOutcome;
pub use worth_execution::ExecutionAllocationPolicy;

#[test]
fn first_post_commit_admission_failure_retains_exact_idempotent_recovery_evidence() {
    let host_request = worth_query_testkit_execution_primary_graph_application_attempt::bridge_host_request::serial_request();
    let resource_request = worth_execution::ExecutionRequest::serial(&host_request);

    let host_request = worth_query_testkit_execution_primary_graph_application_attempt_2::test_request_policy::serial_request();
    let request_execution = &worth_execution::ExecutionRequest::serial(&host_request);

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
    let _live = world
        .application
        .runtime_for_test()
        .primary_provider_for_test()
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
    let published_snapshot_baseline = world
        .application
        .runtime_for_test()
        .primary_provider_for_test()
        .graph_for_test()
        .with_runtime(request_execution, |runtime| {
            runtime
                .storage_access()
                .storage_stats(request_execution)
                .unwrap()
                .published_snapshot_handle_count
        });
    let first = world
        .application
        .with_host_advancement(|phase| {
            admitted_program_with_emit(
                &phase,
                &world,
                &principal,
                &account,
                &request,
                "post-commit-recovery",
                Some("post-commit-effect"),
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
                "post-commit-recovery",
            )
        })
        .expect("the fixture read owns its installed host call");

    world.faults.fail_next_post_commit_snapshot();
    let WorthQueryApplicationCommitOutcome::Committed(first_receipt) =
        world.application.compare_and_commit(
            first,
            CommitPlan::ordinary(idempotency(196, 197)),
            ExecutionAllocationPolicy::SystemAllocation,
        )
    else {
        panic!("exact committed evidence must recover the post-commit admission failure");
    };
    assert_eq!(
        world.faults.failed_post_commit_snapshot_consumption_count(),
        1,
        "the injected post-commit snapshot failure must be consumed"
    );
    assert!(
        !world
            .application
            .runtime_for_test()
            .primary_provider_for_test()
            .has_pending_application_publication_for_test(),
        "automatic recovery must clear the retained publication state"
    );
    let WorthQueryApplicationCommitOutcome::RecoveredCommitted(recovered) =
        world.application.compare_and_commit(
            retry,
            CommitPlan::ordinary(idempotency(196, 197)),
            ExecutionAllocationPolicy::SystemAllocation,
        )
    else {
        panic!("equivalent retry must resolve the exact committed evidence");
    };
    worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::recorded_receipt::assert_original(
        &recovered,
        &first_receipt,
    );
    assert_eq!(first_receipt.emitted_effect_count(), 1);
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
        Some("post-commit-effect")
    );
    assert!(world
        .application
        .runtime_for_test()
        .primary_provider_for_test()
        .retained_application_commit_basis_for_test(first_receipt.commit_reference())
        .is_some());
    let bridge_head = world
        .application
        .runtime_for_test()
        .primary_provider_for_test()
        .graph_for_test()
        .relational_bridge_source()
        .load_branch_head_patch(
            &worth_query_execution::court_doors_for_test::domain_computation::primary_graph::application_branch::primary_truth_branch_identity(),
            resource_request,
        )
        .expect("post-commit recovery binds the exact Bridge head");
    assert_eq!(
        bridge_head.commit_identity(),
        &worth_runtime_bridge::facade::TruthCommitIdentity::from_relational_commit_id(
            first_receipt.commit_reference().commit_id.0,
        )
    );
    assert_eq!(
        world
            .application
            .runtime_for_test()
            .primary_provider_for_test()
            .graph_for_test()
            .with_runtime(request_execution, |runtime| {
                runtime
                    .storage_access()
                    .storage_stats(request_execution)
                    .unwrap()
                    .published_snapshot_handle_count
            }),
        published_snapshot_baseline,
        "post-commit recovery must release every temporary snapshot owner"
    );
}

pub use worth_runtime_bridge::facade::TruthBranchHeadSource;

#[path = "correction_cutover/mod.rs"]
pub mod correction_cutover;
#[path = "recovery_capacity_denies_before_any_selected_product_head_moves/mod.rs"]
pub mod recovery_capacity_denies_before_any_selected_product_head_moves;
#[path = "unwind/mod.rs"]
pub mod unwind;
