use crate::runtime::tests::support::*;
use crate::runtime::tests::worker_runtime::fixtures::portable_counter_graph::{
    portable_counter_publication, set_counter,
};
use crate::runtime::worker_host::WorkerRuntimeShell;

fn worker_shell_with_counter_graph() -> WorkerRuntimeShell {
    let mut worker_shell = WorkerRuntimeShell::new(RuntimePolicySpec::default()).unwrap();
    worker_shell
        .publish_graph(portable_counter_publication())
        .unwrap();
    worker_shell
}

fn restore_feature_branch_after_main_churn() -> (WorkerRuntimeShell, u64) {
    let mut worker_shell = worker_shell_with_counter_graph();
    let main_branch = worker_shell.branch_truth_envelope().unwrap();
    let feature_branch = worker_shell
        .create_branch("worker-replay-feature".to_owned())
        .unwrap();
    worker_shell.switch_branch(feature_branch.id.0).unwrap();
    worker_shell
        .apply_committed_transaction(set_counter(11.0))
        .unwrap();
    let feature_snapshot = worker_shell.branch_snapshot(feature_branch.id.0).unwrap();
    worker_shell.switch_branch(main_branch.branch_id).unwrap();
    worker_shell
        .apply_committed_transaction(set_counter(3.0))
        .unwrap();
    worker_shell
        .restore_branch_snapshot_with_capability_report(feature_branch.id.0, feature_snapshot)
        .unwrap();
    (worker_shell, feature_branch.id.0)
}

#[test]
fn worker_replay_restore_recovers_feature_after_main_branch_advances() {
    let (mut worker_shell, feature_branch_id) = restore_feature_branch_after_main_churn();

    worker_shell.switch_branch(feature_branch_id).unwrap();
    assert_eq!(
        worker_shell.read_value("doubleCounter").unwrap(),
        SignalValue::Number(22.0)
    );
}
