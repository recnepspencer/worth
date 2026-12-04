//! Issue #423: each automatic run and close capture owns its own allowance.
//! Synchronous upkeep runs each due checkpoint before the commit returns.
use super::*;

/// One run here charges roughly 130K-650K work, growing with the Home; the
/// sixteen captures below exceed this allowance many times over together.
const MAINTENANCE_WORK: u64 = 1 << 20;
const CYCLES: u64 = 15;

#[test]
fn repeated_automatic_maintenance_never_exhausts_a_lifetime_allowance_before_close() {
    let directory = tempfile::tempdir().unwrap();
    let policy = worth_execution::SerialRequest::from_memory(
        worth_execution::SerialMemoryBudget::new(Some(16 << 20)),
        worth_execution::CancellationToken::new(),
        None,
    );
    let execution = ExecutionRequest::serial(&policy);
    let home = super::open_attached_home(&directory, &execution);
    // Every commit crosses the count threshold, so every run captures.
    let limits = crate::ApplicationHomeCheckpointLimits::new(
        std::num::NonZeroU64::MIN,
        std::num::NonZeroU64::MAX,
    )
    .with_maintenance_allowance(
        std::num::NonZeroU64::new(MAINTENANCE_WORK).unwrap(),
        std::num::NonZeroU64::new(16 << 20).unwrap(),
    )
    .with_maintenance_mode(crate::MaintenanceExecutionMode::SynchronousOnCommit);
    let operation = home.checkpoint_operation(limits).unwrap();
    operation.install_home_checkpoint_maintenance().unwrap();
    for cycle in 1..=CYCLES {
        crate::tests::native_schema::commit(
            home.relational().runtime(),
            &execution,
            &format!("maintenance-{cycle}"),
        );
        let automatic = operation
            .automatic_checkpoint_maintenance(&execution)
            .unwrap_or_else(|cause| panic!("automatic run {cycle}: {cause:?}"))
            .expect("the crossing is due");
        assert_eq!(automatic.generation(), cycle);
    }
    // Close capture uses the SAME installed worker after every earlier run.
    crate::tests::native_schema::commit(home.relational().runtime(), &execution, "closing");
    let close = operation.checkpoint_for_close().unwrap();
    assert_eq!(close.generation(), CYCLES + 1);
    assert!(!operation.checkpoint_maintenance_is_active());
    drop(operation);
    drop(home);
}
