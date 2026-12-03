//! Observing a live atomic lease does not publish a durable frame.
use super::super::managed_runs::start_running_managed_work;
use super::*;
use worth_query_execution::facade::domain_computation::WorthQueryManagedRunTerminalKind as Terminal;

#[test]
fn observing_a_running_atomic_call_does_not_spill_its_lease() {
    let location = fixture::location();
    let lease = checkpoint_capture::lease(256 << 20);
    let execution = worth_execution::ExecutionRequest::leased(&lease);
    let home = open_at(&location, StoreCommitDurability::StrictFullSync, execution);
    let (_, live) = scope();
    let running = start_running_managed_work(&home, &live);
    assert!(home.primary_graph().managed_run_obligations().is_empty());
    let receipt = running
        .abandon()
        .cleanup()
        .expect("owner-thread abandonment cleanup");
    assert_eq!(receipt.inspection().terminal(), Terminal::Failed);
    home.close(&execution)
        .unwrap_or_else(|refused| panic!("Home settles the failed call: {refused:?}"))
        .reclaim();
}
