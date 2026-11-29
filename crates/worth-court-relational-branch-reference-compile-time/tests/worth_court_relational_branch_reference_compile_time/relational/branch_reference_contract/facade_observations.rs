use worth_relational::facade;
use worth_testkit_relational::durable_publication::{create_entity_outcome, memory_runtime};
use worth_testkit_relational::shared_relational_certification_test_execution_policy::serial_request;

#[test]
fn admitted_observation_opens_its_selected_root_after_branch_movement() {
    let host_request = serial_request();
    let execution = &worth_execution::ExecutionRequest::serial(&host_request);

    let runtime = memory_runtime();
    let first = create_entity_outcome(execution, &runtime, "observed");
    let first_version = first.version_id;
    let identity = runtime.main_branch_identity();
    let (_, basis) = runtime.observe_branch(&identity).unwrap();
    let observation = basis.observation();
    assert!(runtime
        .snapshots()
        .release_snapshot(&first.snapshot)
        .is_ok());

    let second = create_entity_outcome(execution, &runtime, "later");
    let observed = runtime
        .snapshots()
        .snapshot_for_observation(&observation)
        .expect("admitted observation keeps its exact immutable root");

    assert_eq!(observed.version_id(), first_version);
    assert_eq!(observed.branch_id(), identity.branch_id());
    assert!(runtime
        .read_truth()
        .read_snapshot(&observed, execution)
        .expect("read request remains live")
        .is_some());
    assert!(runtime.snapshots().release_snapshot(&observed).is_ok());
    assert!(runtime
        .snapshots()
        .release_snapshot(&second.snapshot)
        .is_ok());
}

#[test]
fn foreign_runtime_identity_cannot_admit_a_branch_observation() {
    let runtime = memory_runtime();
    let foreign = memory_runtime();
    let foreign_identity = foreign.main_branch_identity();

    assert!(matches!(
        runtime.observe_branch(&foreign_identity),
        Err(facade::branch::RelationalBranchBasisDenial::ForeignRuntime { .. })
    ));
}
