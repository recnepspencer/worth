use super::*;

fn prepare_on_main(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    runtime: &RelationalRuntime,
    key: &str,
) -> crate::mvcc::PreparedRelationalCommitCandidate {
    let mut transaction = test_owner_begin_transaction_for_main(runtime);
    transaction
        .push_batch(
            batch_create(key),
            worth_execution::ExecutionAllocationPolicy::SystemAllocation,
        )
        .expect("candidate stages");
    runtime
        .prepare_branch_transaction(execution, transaction)
        .expect("candidate prepares")
}

#[test]
fn companion_root_mismatch_after_a_same_head_winner_reports_the_stale_head() {
    let host_request = crate::test_execution_policy::serial_request();
    let execution = &worth_execution::ExecutionRequest::serial(&host_request);

    let runtime = runtime_with_test_schema();
    create_entity(execution, &runtime, "same-head-anchor");
    let handle = snapshot_for_owner_branch(&runtime, &BranchId("main".to_owned()));
    let pending = runtime
        .publication_companion_port()
        .begin_required_registration()
        .expect("required registration begins");
    let cell = pending
        .with_branch_cell_at_head(
            &runtime,
            &runtime.main_branch_identity(),
            Arc::new(0_u64),
            |cell| cell,
        )
        .expect("the cell belongs to the selected source");
    let calls = Arc::new(AtomicUsize::new(0));
    let _registration = pending
        .activate(Arc::new(CountingCompanion {
            cell: cell.clone(),
            calls: Arc::clone(&calls),
        }))
        .expect("the participant is active");

    let winner = prepare_on_main(execution, &runtime, "same-head-winner");
    let loser = prepare_on_main(execution, &runtime, "same-head-loser");
    let RelationalPublicationOutcome::Performed(performed) = runtime
        .publication_port()
        .compare_and_publish(execution, winner)
    else {
        panic!("the first same-head publisher performs");
    };
    let committed = runtime
        .settle_performed_publication(performed)
        .expect("the winner settles");
    // The companion now selects the winner's root, so its preflight reports
    // SelectedSourceMismatch; the moved head outranks that deferral.
    let RelationalPublicationOutcome::Stale(stale) = runtime
        .publication_port()
        .compare_and_publish(execution, loser)
    else {
        panic!("a same-head loser observes the stale head, not a companion deferral");
    };
    assert_ne!(stale.observed(), stale.expected());
    assert_eq!(calls.load(Ordering::Relaxed), 1);
    release_test_commit_snapshot(&runtime, &committed);
    runtime
        .snapshots()
        .release_snapshot(&handle)
        .expect("the selected snapshot releases");
}
