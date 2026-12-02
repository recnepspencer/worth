//! An atomic managed run's retention record rides in its commit's WAL
//! member. Observing managed runs reports only durable rows, so every row an
//! observation returns survives the Home's abandonment, and discharging one,
//! which observes under its publication driver, completes.
use super::super::managed_runs::start_running_managed_work;
use super::*;
use worth_query_execution::facade::domain_computation::WorthQueryManagedRunTerminalKind as Terminal;
use worth_query_host::facade::primary_graph::QueryManagedRunPosture;

#[test]
fn every_observed_managed_run_row_survives_home_abandonment_and_discharges() {
    let location = fixture::location();
    let lease = checkpoint_capture::lease(256 << 20);
    let execution = worth_execution::ExecutionRequest::leased(&lease);
    let home = open_at(&location, StoreCommitDurability::StrictFullSync, execution);
    let (_, live) = scope();
    let running = start_running_managed_work(&home, &live);
    let observed = home.primary_graph().managed_run_obligations();
    let [active] = observed.as_slice() else {
        panic!("one observed managed run: {observed:?}");
    };
    assert_eq!(active.posture, QueryManagedRunPosture::Active);
    let identity = active.identity;
    let receipt = running
        .abandon()
        .cleanup()
        .expect("owner-thread abandonment cleanup");
    assert_eq!(receipt.inspection().terminal(), Terminal::Failed);
    let observed = home.primary_graph().managed_run_obligations();
    let [cleaned] = observed.as_slice() else {
        panic!("the same observed managed run: {observed:?}");
    };
    assert_eq!(cleaned.identity, identity);
    let cleaned = cleaned.clone();
    // Abandon without close: whatever is still staged is lost, but no
    // observed row may be.
    drop(home);
    let home = reopen_at(&location, execution);
    let rows = home.primary_graph().managed_run_obligations();
    let [cold] = rows.as_slice() else {
        panic!("the observed managed run survives abandonment: {rows:?}");
    };
    assert_eq!(cold.identity, identity);
    assert_eq!(cold.logical_run, cleaned.logical_run);
    assert_eq!(cold.attempt, cleaned.attempt);
    assert_eq!(
        cold.posture, cleaned.posture,
        "the observed row survives exactly"
    );
    home.primary_graph()
        .with_host_advancement(|phase| home.primary_graph().discharge_managed_run(&phase, identity))
        .unwrap()
        .unwrap();
    assert!(home.primary_graph().managed_run_obligations().is_empty());
    home.close(&execution)
        .unwrap_or_else(|refused| panic!("discharged Home closes: {refused:?}"))
        .reclaim();
}
