use crate::runtime::tests::support::*;
use crate::runtime::tests::worker_runtime::fixtures::portable_counter_graph::{
    set_counter, worker_shell_with_counter_graph,
};
use crate::runtime::worker_host::WorkerRuntimeShell;

fn worker_shell_with_checkpoint_and_retained_history() -> (
    WorkerRuntimeShell,
    u64,
    worth_signal::facade::history::RuntimeSnapshot,
) {
    let mut worker_shell = worker_shell_with_counter_graph();
    let feature_branch = worker_shell
        .create_branch("worker-checkpoint-feature".to_owned())
        .unwrap();
    worker_shell.switch_branch(feature_branch.id.0).unwrap();
    worker_shell
        .apply_committed_transaction(set_counter(5.0))
        .unwrap();
    let checkpoint = worker_shell.branch_snapshot(feature_branch.id.0).unwrap();
    worker_shell
        .apply_committed_transaction(set_counter(8.0))
        .unwrap();
    worker_shell
        .apply_committed_transaction(set_counter(13.0))
        .unwrap();

    (worker_shell, feature_branch.id.0, checkpoint)
}

#[test]
fn worker_replay_checkpoint_retained_history_reports_checkpoint_plus_suffix() {
    let (mut worker_shell, branch_id, checkpoint) =
        worker_shell_with_checkpoint_and_retained_history();
    let report = worker_shell
        .record_worker_replay_checkpoint_retained_history(branch_id, checkpoint)
        .unwrap();

    assert_eq!(report.envelope_family, "replayCheckpointRetainedHistory");
    assert_eq!(report.checkpoint_artifact, "workerBranchCheckpointSnapshot");
    assert_eq!(
        report.retained_history_artifact,
        "checkpointPlusRetainedReplayHistory"
    );
    assert_eq!(
        report.exact_restore_artifact,
        "checkpointPlusRetainedReplayHistory"
    );
    assert_eq!(report.incompatibility_artifact, "none");
    assert_eq!(report.fallback_count, 0);
    assert!(report.checkpoint_replay_cursor > 0);
    assert!(report.retained_replay_frame_count > 0);
    assert!(report.full_replay_frame_count >= report.retained_replay_frame_count);
    assert_digest_shape(&report.worker_first_truth_digest);
    assert_digest_shape(&report.checkpoint_digest);
    assert_digest_shape(&report.full_replay_digest);
    assert_digest_shape(&report.retained_history_digest);
    assert_digest_shape(&report.replay_restore_digest);
    assert_digest_shape(&report.capability_availability_digest);
    assert_digest_shape(&report.replay_import_compatibility_digest);
    assert_digest_shape(&report.placement_identity_digest);
    assert_digest_shape(&report.lowered_plan_identity_digest);
    assert_eq!(
        worker_shell.read_value("doubleCounter").unwrap(),
        SignalValue::Number(26.0)
    );
}

#[test]
fn worker_replay_checkpoint_retained_history_rejects_checkpoint_without_suffix() {
    let mut worker_shell = worker_shell_with_counter_graph();
    let feature_branch = worker_shell
        .create_branch("worker-empty-suffix-feature".to_owned())
        .unwrap();
    worker_shell.switch_branch(feature_branch.id.0).unwrap();
    worker_shell
        .apply_committed_transaction(set_counter(5.0))
        .unwrap();
    let checkpoint = worker_shell.branch_snapshot(feature_branch.id.0).unwrap();

    let error = worker_shell
        .record_worker_replay_checkpoint_retained_history(feature_branch.id.0, checkpoint)
        .unwrap_err();

    assert!(error.message.contains("retained history after checkpoint"));
}

#[test]
fn worker_replay_checkpoint_retained_history_rejects_cross_branch_checkpoint() {
    let mut worker_shell = worker_shell_with_counter_graph();
    let main_branch = worker_shell.branch_truth_envelope().unwrap();
    let main_checkpoint = worker_shell.branch_snapshot(main_branch.branch_id).unwrap();
    let feature_branch = worker_shell
        .create_branch("worker-cross-branch-feature".to_owned())
        .unwrap();
    worker_shell.switch_branch(feature_branch.id.0).unwrap();
    worker_shell
        .apply_committed_transaction(set_counter(9.0))
        .unwrap();

    let error = worker_shell
        .record_worker_replay_checkpoint_retained_history(feature_branch.id.0, main_checkpoint)
        .unwrap_err();

    assert!(error
        .message
        .contains("checkpoint from the certified branch"));
}
