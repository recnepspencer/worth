//! The Home's backlog drainer publishes the WAL-first committed backlog on
//! its own thread: while upkeep is occupied by a cycle, and joined with it.
use super::background_upkeep::eventually;
use super::*;

/// Far more commits than the default backlog bounds hold.
const OUTRUN_LIMIT: usize = 400;

fn serial_policy() -> worth_execution::SerialRequest {
    worth_execution::SerialRequest::from_memory(
        worth_execution::SerialMemoryBudget::new(Some(16 << 20)),
        worth_execution::CancellationToken::new(),
        None,
    )
}

/// Every commit is due by count, so every wake asks upkeep for a cycle.
fn every_commit_due() -> crate::ApplicationHomeCheckpointLimits {
    crate::ApplicationHomeCheckpointLimits::new(
        std::num::NonZeroU64::MIN,
        std::num::NonZeroU64::MAX,
    )
}

#[test]
fn the_backlog_drains_while_upkeep_holds_its_thread_for_a_cycle() {
    let directory = tempfile::tempdir().unwrap();
    let policy = serial_policy();
    let execution = ExecutionRequest::serial(&policy);
    let home = super::open_attached_home(&directory, &execution);
    let operation = home.checkpoint_operation(every_commit_due()).unwrap();
    operation.install_home_checkpoint_maintenance().unwrap();
    // The next cycle occupies the upkeep thread until the Home is dropped,
    // as a seconds-long checkpoint does, before it writes anything.
    let probe = operation.hold_next_upkeep_cycle();
    let runtime = home.relational().runtime();
    crate::tests::native_schema::commit(runtime, &execution, "occupies-upkeep");
    assert!(matches!(
        operation.automatic_checkpoint_maintenance(&execution),
        Ok(None)
    ));
    eventually(|| probe().0);
    let serving = &home.home.context.serving;
    let mut committed = 0;
    while !serving.committed_backlog_drain_due() {
        assert!(
            committed < OUTRUN_LIMIT,
            "the backlog never reached the soft bound"
        );
        crate::tests::native_schema::commit(runtime, &execution, &format!("soft-{committed}"));
        committed += 1;
    }
    assert!(matches!(
        operation.automatic_checkpoint_maintenance(&execution),
        Ok(None)
    ));
    // No commit reached the hard bound: only the drainer can publish it.
    eventually(|| serving.committed_backlog_bytes() == 0);
    assert_eq!(probe(), (true, false), "the held cycle did not stay held");
    assert_eq!(
        home.home.context.checkpoint.acknowledged_native()[0],
        0,
        "a checkpoint, not the drainer, published the backlog"
    );
    let acknowledged = crate::tests::native_schema::artifacts(&execution, runtime);
    drop(operation);
    drop(home);
    assert!(probe().1, "Home drop returned before its threads exited");
    // The drained roots and the WAL recover every acknowledged commit.
    let reopened = super::open_attached_home(&directory, &execution);
    assert_eq!(
        crate::tests::native_schema::artifacts(&execution, reopened.relational().runtime()),
        acknowledged
    );
}

#[test]
fn retirement_joins_the_drainer_and_returns_its_delegation() {
    let directory = tempfile::tempdir().unwrap();
    let policy = serial_policy();
    let execution = ExecutionRequest::serial(&policy);
    let home = super::open_attached_home(&directory, &execution);
    let operation = home.checkpoint_operation(every_commit_due()).unwrap();
    let serving = &home.home.context.serving;
    operation.install_home_checkpoint_maintenance().unwrap();
    assert!(
        serving.delegate_committed_backlog_drain().is_none(),
        "the installed drainer does not hold the backlog drain delegation"
    );
    operation.retire_checkpoint_maintenance().unwrap();
    // Joined, the drainer released it: commits publish at the soft bound again.
    assert!(
        serving.delegate_committed_backlog_drain().is_some(),
        "a retired drainer kept the backlog drain delegation"
    );
}
