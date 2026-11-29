//! Original pinned readers and divergent branch truth across actual source recovery.
use super::checkpoint_recovery_observation::snapshot_for_branch as snapshot_for_owner_branch;
use super::*;
use worth_relational::facade::history::BranchId;
#[test]
fn shared_restored_substrate_keeps_a_pinned_reader_exact_after_next_write() {
    let host_request = worth_testkit_relational::shared_relational_certification_test_execution_policy::serial_request();
    let execution = &worth_execution::ExecutionRequest::serial(&host_request);

    let medium = TestDurableMedium::new();
    let source = durable_runtime(&medium);
    create_entity(execution, &source, "reuse-reader-seed");
    medium.file_checkpoint(capture(execution, &source));
    let (recovered, _) = recover(execution, &medium);

    let main = BranchId("main".into());
    let pinned = snapshot_for_owner_branch(&recovered, &main);
    create_entity(execution, &recovered, "reuse-reader-next");
    assert_eq!(
        recovered
            .read_truth()
            .read_snapshot(&pinned, execution)
            .expect("read request remains live")
            .unwrap()
            .entities()
            .len(),
        1
    );
    let latest = snapshot_for_owner_branch(&recovered, &main);
    assert_eq!(
        recovered
            .read_truth()
            .read_snapshot(&latest, execution)
            .expect("read request remains live")
            .unwrap()
            .entities()
            .len(),
        2
    );
}
