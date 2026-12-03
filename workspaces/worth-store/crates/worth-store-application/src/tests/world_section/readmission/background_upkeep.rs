//! Background upkeep runs due checkpoints on the Home's own thread: commits
//! continue beside it, wait only at the hard WAL bound, and close joins it.
use super::*;

const COMMITS: u64 = 12;

fn serial_policy() -> worth_execution::SerialRequest {
    worth_execution::SerialRequest::from_memory(
        worth_execution::SerialMemoryBudget::new(Some(16 << 20)),
        worth_execution::CancellationToken::new(),
        None,
    )
}

/// Every commit is due by count; the default WAL bound is far above them.
fn every_commit_due() -> crate::ApplicationHomeCheckpointLimits {
    crate::ApplicationHomeCheckpointLimits::new(
        std::num::NonZeroU64::MIN,
        std::num::NonZeroU64::MAX,
    )
}

#[test]
fn commits_continue_beside_background_checkpoints_without_refusal() {
    let directory = tempfile::tempdir().unwrap();
    let policy = serial_policy();
    let execution = ExecutionRequest::serial(&policy);
    let home = super::open_attached_home(&directory, &execution);
    let operation = home.checkpoint_operation(every_commit_due()).unwrap();
    operation.install_home_checkpoint_maintenance().unwrap();
    for commit in 1..=COMMITS {
        // `commit` unwraps: a Busy or ScopeConflict refusal raised by a
        // concurrent upkeep checkpoint or reclaim fails here.
        crate::tests::native_schema::commit(
            home.relational().runtime(),
            &execution,
            &format!("beside-{commit}"),
        );
        // Below the hard bound the wake returns without running the checkpoint.
        assert!(matches!(
            operation.automatic_checkpoint_maintenance(),
            Ok(None)
        ));
    }
    let close = operation.checkpoint_for_close().unwrap();
    assert!(close.generation() >= 1);
    assert!(!operation.checkpoint_maintenance_is_active());
}

#[test]
fn hard_wal_debt_waits_for_a_relieving_background_checkpoint() {
    let directory = tempfile::tempdir().unwrap();
    let policy = serial_policy();
    let execution = ExecutionRequest::serial(&policy);
    let home = super::open_attached_home(&directory, &execution);
    // One uncovered WAL byte makes a checkpoint due; the default hard bound
    // is four bytes, which every commit's WAL frame exceeds.
    let limits =
        crate::ApplicationHomeCheckpointLimits::default().with_wal_bytes(std::num::NonZeroU64::MIN);
    assert_eq!(limits.hard_wal_backpressure_bytes().get(), 4);
    let operation = home.checkpoint_operation(limits).unwrap();
    operation.install_home_checkpoint_maintenance().unwrap();
    for commit in 1..=COMMITS {
        crate::tests::native_schema::commit(
            home.relational().runtime(),
            &execution,
            &format!("debt-{commit}"),
        );
        // The result stays on the upkeep thread, yet return waits for it.
        assert!(matches!(
            operation.automatic_checkpoint_maintenance(),
            Ok(None)
        ));
    }
    // Each wait returned only after an upkeep checkpoint covered that commit's
    // WAL, so exactly one generation per commit precedes the close capture.
    crate::tests::native_schema::commit(home.relational().runtime(), &execution, "closing");
    let close = operation.checkpoint_for_close().unwrap();
    assert_eq!(close.generation(), COMMITS + 1);
}

#[test]
fn retirement_joins_upkeep_and_reports_its_panicked_cycle() {
    let directory = tempfile::tempdir().unwrap();
    let policy = serial_policy();
    let execution = ExecutionRequest::serial(&policy);
    let home = super::open_attached_home(&directory, &execution);
    // At the hard bound the wake waits for the cycle, so it observes it.
    let limits =
        crate::ApplicationHomeCheckpointLimits::default().with_wal_bytes(std::num::NonZeroU64::MIN);
    let operation = home.checkpoint_operation(limits).unwrap();
    operation.install_home_checkpoint_maintenance().unwrap();
    operation.panic_next_upkeep_cycle();
    crate::tests::native_schema::commit(home.relational().runtime(), &execution, "panics");
    assert!(matches!(
        operation.automatic_checkpoint_maintenance(),
        Err(crate::ApplicationHomeCheckpointDenial::Maintenance(
            crate::ApplicationHomeCheckpointMaintenanceDenial::WorkerPanicked
        ))
    ));
    // Joining reports the dead worker, and close capture refuses with it.
    assert!(matches!(
        operation.retire_checkpoint_maintenance(),
        Err(crate::ApplicationHomeCheckpointDenial::Maintenance(
            crate::ApplicationHomeCheckpointMaintenanceDenial::WorkerPanicked
        ))
    ));
    assert!(matches!(
        operation.checkpoint_for_close(),
        Err(crate::ApplicationHomeCheckpointDenial::Maintenance(
            crate::ApplicationHomeCheckpointMaintenanceDenial::WorkerPanicked
        ))
    ));
}
