//! Background upkeep runs due checkpoints on the Home's own thread: commits
//! continue beside it, wait only at the hard WAL bound, and close joins it.
use super::*;
use crate::ApplicationHomeCheckpointDenial::Maintenance;
use crate::ApplicationHomeCheckpointMaintenanceDenial as Upkeep;

const COMMITS: u64 = 12;
/// Generous bound for the upkeep thread to reach an observable state.
const OBSERVATION_LIMIT: std::time::Duration = std::time::Duration::from_secs(60);

pub(super) fn eventually(observed: impl Fn() -> bool) {
    let clock = worth_execution::MonotonicClock::system();
    let until = clock.now() + OBSERVATION_LIMIT;
    while !observed() {
        assert!(clock.now() < until, "upkeep never got there");
        std::thread::yield_now();
    }
}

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
            operation.automatic_checkpoint_maintenance(&execution),
            Ok(None)
        ));
    }
    // The upkeep thread, not the close capture, acknowledges the commits.
    let checkpoint = &home.home.context.checkpoint;
    eventually(|| checkpoint.acknowledged_native()[0] > 0);
    let close = operation.checkpoint_for_close().unwrap();
    assert!(close.generation() >= 2);
    assert!(!operation.checkpoint_maintenance_is_active());
}

#[test]
fn hard_wal_debt_refuses_after_two_cycles_that_publish_no_checkpoint() {
    let directory = tempfile::tempdir().unwrap();
    let policy = serial_policy();
    let execution = ExecutionRequest::serial(&policy);
    let home = super::open_attached_home(&directory, &execution);
    // One work unit cannot fund a checkpoint, so no cycle relieves the debt.
    let limits = crate::ApplicationHomeCheckpointLimits::default()
        .with_wal_bytes(std::num::NonZeroU64::MIN)
        .with_maintenance_allowance(
            std::num::NonZeroU64::MIN,
            std::num::NonZeroU64::new(16 << 20).unwrap(),
        );
    let operation = home.checkpoint_operation(limits).unwrap();
    operation.install_home_checkpoint_maintenance().unwrap();
    crate::tests::native_schema::commit(home.relational().runtime(), &execution, "unrelieved");
    assert!(matches!(
        operation.automatic_checkpoint_maintenance(&execution),
        Err(Maintenance(Upkeep::BackpressureExceeded))
    ));
}

#[test]
fn dropping_a_home_mid_cycle_cancels_and_joins_its_upkeep_thread() {
    let directory = tempfile::tempdir().unwrap();
    let policy = serial_policy();
    let execution = ExecutionRequest::serial(&policy);
    let home = super::open_attached_home(&directory, &execution);
    let operation = home.checkpoint_operation(every_commit_due()).unwrap();
    operation.install_home_checkpoint_maintenance().unwrap();
    let probe = operation.hold_next_upkeep_cycle();
    crate::tests::native_schema::commit(home.relational().runtime(), &execution, "in-flight");
    assert!(matches!(
        operation.automatic_checkpoint_maintenance(&execution),
        Ok(None)
    ));
    // The cycle now holds its own checkpoint-owner and serving references
    // and continues only once the worker is cancelled.
    eventually(|| probe().0);
    drop(operation);
    drop(home);
    assert!(
        probe().1,
        "Home drop returned before its upkeep thread exited"
    );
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
            operation.automatic_checkpoint_maintenance(&execution),
            Ok(None)
        ));
    }
    // Each wait returned only after an upkeep checkpoint covered that commit's
    // WAL, so exactly one generation per commit precedes the close capture.
    crate::tests::native_schema::commit(home.relational().runtime(), &execution, "closing");
    let close = operation.checkpoint_for_close().unwrap();
    assert_eq!(close.generation(), COMMITS + 1);
}

/// A Home whose next upkeep cycle panics, observed by a commit at the bound.
fn home_with_panicked_upkeep(
    directory: &tempfile::TempDir,
    execution: &ExecutionRequest<'_, '_>,
) -> (
    WorldReadmittedApplicationHome<(), (), (), (), ()>,
    crate::ApplicationHomeCheckpointOperation,
) {
    let home = super::open_attached_home(directory, execution);
    // At the hard bound the wake waits for the cycle, so it observes it.
    let limits =
        crate::ApplicationHomeCheckpointLimits::default().with_wal_bytes(std::num::NonZeroU64::MIN);
    let operation = home.checkpoint_operation(limits).unwrap();
    operation.install_home_checkpoint_maintenance().unwrap();
    operation.panic_next_upkeep_cycle();
    crate::tests::native_schema::commit(home.relational().runtime(), execution, "panics");
    assert!(matches!(
        operation.automatic_checkpoint_maintenance(&execution),
        Err(Maintenance(Upkeep::WorkerPanicked))
    ));
    // The dead worker released the drain before its exit was observable.
    assert!(
        home.home
            .context
            .serving
            .delegate_committed_backlog_drain()
            .is_some(),
        "a panicked upkeep worker kept the backlog drain delegation"
    );
    (home, operation)
}

#[test]
fn retired_upkeep_keeps_refusing_after_its_panicked_cycle() {
    let directory = tempfile::tempdir().unwrap();
    let policy = serial_policy();
    let execution = ExecutionRequest::serial(&policy);
    let (_home, operation) = home_with_panicked_upkeep(&directory, &execution);
    // Joining reports the dead worker; later automatic upkeep never falls
    // back to a synchronous checkpoint, and close capture refuses with it.
    for refused in [
        operation.retire_checkpoint_maintenance().map(|()| None),
        operation.automatic_checkpoint_maintenance(&execution),
        operation.checkpoint_for_close().map(Some),
    ] {
        assert!(matches!(refused, Err(Maintenance(Upkeep::WorkerPanicked))));
    }
}

#[test]
fn home_close_joins_upkeep_and_reports_its_panicked_cycle() {
    let directory = tempfile::tempdir().unwrap();
    let policy = serial_policy();
    let execution = ExecutionRequest::serial(&policy);
    let (home, operation) = home_with_panicked_upkeep(&directory, &execution);
    drop(operation);
    // Close itself retires upkeep; no Host preflight ran before it.
    let closed = home
        .close(&execution)
        .unwrap_or_else(|refused| panic!("close: {:?}", refused.reason()));
    assert!(matches!(
        closed,
        crate::ApplicationHomeCloseOutcome::Closed {
            checkpoint: Err(Maintenance(Upkeep::WorkerPanicked)),
            ..
        }
    ));
}

#[test]
fn leased_checkpoint_retains_interruption_view_and_keeps_outer_lease_live() {
    let directory = tempfile::tempdir().unwrap();
    let policy = serial_policy();
    let serial = ExecutionRequest::serial(&policy);
    let home = super::open_attached_home(&directory, &serial);
    crate::tests::native_schema::commit(home.relational().runtime(), &serial, "leased");

    let limits = crate::ApplicationHomeCheckpointLimits::default();
    let lease_policy = worth_foundational::ExecutionRequestPolicy::new(
        worth_foundational::ExecutionPosture::Serial,
        worth_foundational::DeterminismContract::CanonicalBitwise,
        worth_foundational::ExecutionBudget::new(
            std::num::NonZeroUsize::MIN,
            Some(limits.maintenance_memory_bytes().get()),
            Some(limits.maintenance_work().get()),
        ),
    );
    let cancellation = worth_execution::CancellationSource::new();
    let outer = worth_execution::ExecutionResourceLease::serial(worth_execution::LeaseRequest {
        policy: lease_policy,
        cancellation: cancellation.token(),
        deadline: None,
    })
    .unwrap();
    let outer_req = ExecutionRequest::leased(&outer);
    let (view, _) = outer_req
        .run_native_with_checkpoint(|_| {
            let child = outer.controlled_child(cancellation.token(), None);
            let leased = ExecutionRequest::leased(&child);
            let view = crate::checkpoint::reclaim::retain_interruption_view(&leased).expect(
                "leased reclaim must retain its interruption view without UnrelatedNestedLease",
            );
            assert!(view.check_live().is_ok());
            home.checkpoint_operation(limits)
                .unwrap()
                .checkpoint(&leased)
                .unwrap();
            view
        })
        .expect("leased checkpoint and reclaim must not latch an UnrelatedNestedLease stop");
    cancellation.cancel();
    assert!(view.check_live().is_err());
}
