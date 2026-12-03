use super::atomic_merge_court::merge;
use super::measure::MeasureEvent;
use super::placement_edit::LinkFrame;
use super::program::MeasureConfig;
use super::sizing::{Deepen, Widen};
use super::*;
use std::cell::Cell;
use std::sync::{Arc, Mutex};
use worth_query_host::facade::branches::{BranchName, MergeOutcome};
use worth_query_host::facade::product::WorthQueryProductBranch as Branch;

thread_local! {
    pub(super) static DEFER_RECOMPUTATION: Cell<bool> = const { Cell::new(false) };
}

type Trace = Arc<Mutex<Vec<MeasureEvent>>>;

fn record_dispatch(case: &str, trace: &Trace) {
    let Some(dir) = std::env::var_os("WORTH_DST_TRACE_DIR") else {
        return;
    };
    let fresh = match trace.lock().unwrap().first() {
        Some(MeasureEvent::Fresh(_)) => true,
        Some(MeasureEvent::Preserved(_)) => false,
        other => panic!("expected a Preserve producer contact, got {other:?}"),
    };
    let dir = Path::new(&dir);
    std::fs::create_dir_all(dir).unwrap();
    let observed = serde_json::json!({ "fresh": fresh });
    std::fs::write(
        dir.join(format!("producer_dispatch_{case}.json")),
        observed.to_string(),
    )
    .unwrap();
}

fn framed(directory: Option<&Path>, trace: &Trace) -> Workshop {
    let clock = WorthQueryAdmissionClock::system();
    let home = program::open_with_config(
        directory,
        &clock,
        MeasureConfig {
            trace: Some(trace.clone()),
            framed_parts: true,
            ..MeasureConfig::default()
        },
    );
    Workshop { home, clock }
}

fn fork(session: &Session<'_>) -> Branch {
    let branches = session.branches();
    let main = session.branch();
    let at = branches.observe(main).unwrap().revision();
    branches
        .create_branch(main, &BranchName::new("side").unwrap(), at)
        .unwrap()
        .branch()
}

fn merge_without_followup(session: &Session<'_>, side: Branch) -> MergeOutcome {
    DEFER_RECOMPUTATION.set(true);
    let settled = merge(session, side);
    DEFER_RECOMPUTATION.set(false);
    settled
}

#[test]
fn merge_recomputes_a_cross_record_dependent_with_the_fresh_producer() {
    let trace = Trace::default();
    let workshop = framed(None, &trace);
    let session = workshop.session();
    assert_eq!(measure(&workshop, &session, 2), 1);
    assert_eq!(footprint(&session, 2), Some(8));
    let side = fork(&session);
    session.run(Deepen { part: 3, depth: 4 }).unwrap();
    session
        .clone()
        .on_branch(side)
        .run(Widen { part: 1, width: 5 })
        .unwrap();
    trace.lock().unwrap().clear();
    let MergeOutcome::Merged { recomputed, .. } = merge(&session, side) else {
        panic!("the disjoint changes must merge");
    };
    assert!(recomputed.is_complete(), "{recomputed:?}");
    assert_eq!(footprint(&session, 2), Some(11));
    record_dispatch("remaining", &trace);
    assert_eq!(*trace.lock().unwrap(), [MeasureEvent::Fresh(2)]);
}

#[test]
fn relation_only_settlement_recovery_runs_the_fresh_producer() {
    let trace = Trace::default();
    let workshop = framed(None, &trace);
    let session = workshop.session();
    assert_eq!(measure(&workshop, &session, 2), 1);
    let side = fork(&session);
    session.run(Deepen { part: 3, depth: 4 }).unwrap();
    session
        .clone()
        .on_branch(side)
        .run(LinkFrame { part: 2, frame: 3 })
        .unwrap();
    trace.lock().unwrap().clear();
    assert!(matches!(
        merge_without_followup(&session, side),
        MergeOutcome::Merged { .. },
    ));
    assert!(trace.lock().unwrap().is_empty());
    assert_eq!(footprint(&session, 2), Some(8));
    let recomputed = session.branches().recompute_outputs(session.branch());
    assert!(recomputed.is_complete(), "{recomputed:?}");
    assert_eq!(footprint(&session, 2), Some(10));
    record_dispatch("recovery", &trace);
    assert_eq!(*trace.lock().unwrap(), [MeasureEvent::Fresh(2)]);
}

#[test]
fn lazy_demand_after_reopen_runs_fresh_before_ordinary_reconciliation_resumes() {
    let directory = temp_home("deferred-fresh-output");
    let trace = Trace::default();
    let workshop = framed(Some(&directory), &trace);
    let session = workshop.session();
    assert_eq!(measure(&workshop, &session, 2), 1);
    let side = fork(&session);
    session.run(Deepen { part: 3, depth: 4 }).unwrap();
    let remote = session.clone().on_branch(side);
    remote.run(Widen { part: 2, width: 5 }).unwrap();
    drop(remote);
    trace.lock().unwrap().clear();
    assert!(matches!(
        merge_without_followup(&session, side),
        MergeOutcome::Merged { .. }
    ));
    assert!(trace.lock().unwrap().is_empty());
    assert_eq!(footprint(&session, 2), Some(8));
    drop(session);
    workshop.close();

    let workshop = framed(Some(&directory), &trace);
    let session = workshop.session();
    assert_eq!(measure(&workshop, &session, 2), 1);
    assert_eq!(footprint(&session, 2), Some(17));
    record_dispatch("lazy", &trace);
    assert_eq!(*trace.lock().unwrap(), [MeasureEvent::Fresh(2)]);
    trace.lock().unwrap().clear();
    session.run(Widen { part: 2, width: 6 }).unwrap();
    assert_eq!(measure(&workshop, &session, 2), 1);
    assert_eq!(footprint(&session, 2), Some(20));
    record_dispatch("later_edit", &trace);
    assert_eq!(
        *trace.lock().unwrap(),
        [MeasureEvent::Preserved(2), MeasureEvent::PreviousWidth(5)]
    );
    drop(session);
    workshop.close();
    std::fs::remove_dir_all(directory).unwrap();
}
