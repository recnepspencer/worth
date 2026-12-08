use super::*;

#[test]
fn retained_sibling_reopens_with_its_exact_parent_and_component_bases() {
    let directory = tempfile::tempdir().unwrap();
    let request = crate::workload::serial_request();
    let execution = ExecutionRequest::serial(&request);
    let fixture = open_home(directory.path(), &execution);
    let bootstrap = fixture.bootstrap_root(&execution);
    let root = publish_round(&fixture, &execution, bootstrap.product_branch().clone(), 0);
    drop(bootstrap);
    let source_native = root.basis().relational_basis();
    let source_native_head = source_native.observation().commit_id();
    // Move Native's branch independently while Signal remains at its original
    // head. A current-only fork would select this later Native commit.
    let native = fixture.home.relational().runtime();
    let advanced = crate::workload::commit(
        native,
        &execution,
        source_native.descriptor().branch_id(),
        crate::batches::create(1),
    )
    .unwrap();
    assert_ne!(Some(advanced.commit.commit_id), source_native_head);
    native
        .snapshots()
        .release_snapshot(&advanced.snapshot)
        .unwrap();
    let port = fixture.home.world().branch_port();
    let retained = port
        .admit_retained_branch_source_with_request(&execution, &root)
        .unwrap();
    let intent = ProductBranchCreationIntent::from_source(
        "retained-sibling",
        ProductBranchCreationPlans::new(
            RelationalBranchCreationPlan::ForkExact {
                target: BranchId("retained-sibling-native".into()),
            },
            SignalBranchCreationPlan::fork_exact_named("retained-sibling-signal").unwrap(),
        ),
    )
    .unwrap();
    let cancel = RuntimeWorldCancellationSource::new();
    let outcome = port
        .create_home_product_branch(
            &execution,
            RuntimeWorldHomeBranchCreationRequest::from_retained_source(
                retained,
                fixture.admit_initial_program_source(&root),
                intent,
            ),
            &cancel.token(),
        )
        .unwrap();
    let sibling = finish_branch_creation(&port, &execution, &cancel, outcome);
    let sibling_description = ProductBranchReferenceDescription::from_observation(&sibling);
    let sibling_signal = sibling.basis().signal_basis().branch_id();
    assert_ne!(sibling_signal, root.basis().signal_basis().branch_id());
    drop((root, sibling));
    super::super::world_occurrence_readmission::close(fixture.home, &execution);

    let reopened = open_home(directory.path(), &execution);
    let branch = reopened
        .home
        .world()
        .observation_port()
        .readmit_product_branch_reference(&sibling_description)
        .unwrap();
    let native = branch.basis().relational_basis();
    assert_eq!(native.descriptor().branch_id().0, "retained-sibling-native");
    assert_eq!(native.observation().commit_id(), source_native_head);
    assert_eq!(branch.basis().signal_basis().branch_id(), sibling_signal);
    drop(branch);
    super::super::world_occurrence_readmission::close(reopened.home, &execution);
}
