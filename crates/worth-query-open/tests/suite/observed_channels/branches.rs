use worth_query_host::{Acted, Run, MAIN};
use worth_query_ops::OpsSessionExt;
use worth_query_ops::{ObservedValue, ReportStatus};

use super::{health, Assign, AssignOp, Label, World};
use crate::suite::fixture::{entrant, text};

#[test]
fn hidden_branch_occupancy_cannot_change_main_enrollment() {
    for full in [false, true] {
        let w = World::new();
        let hidden = w.planner.branches().create("hidden").unwrap();
        // No grant on the fork for this new MAIN-only principal.
        let local = w.home.session(entrant(&w.home, "local")).unwrap();
        assert!(local.branches().switch(hidden).is_err());
        if full {
            for session in [&w.planner, &w.worker] {
                session.branches().switch(hidden).unwrap();
                assert_eq!(
                    session.report(7, health(11)).unwrap(),
                    ReportStatus::Accepted
                );
                session.branches().switch(MAIN).unwrap();
            }
        }
        assert_eq!(local.report(1, health(40)).unwrap(), ReportStatus::Accepted);
        assert_eq!(
            w.worker.report(1, health(20)).unwrap(),
            ReportStatus::Accepted
        );
        assert!(matches!(
            w.planner.report(1, health(30)),
            Err(ref e) if e.code() == "HOST_OBSERVATION_CAPACITY"));
        w.planner.branches().delete("hidden").unwrap();
        assert_eq!(
            local.report(1, health(40)).unwrap(),
            ReportStatus::Duplicate
        );
        assert_eq!(
            w.worker.report(1, health(20)).unwrap(),
            ReportStatus::Duplicate
        );
    }
}

#[test]
fn deactivation_releases_capacity_and_reactivation_cannot_revive_a_slot() {
    let w = World::new();
    let extra = w.home.session(entrant(&w.home, "extra")).unwrap();
    w.worker.report(9, health(20)).unwrap();
    w.planner.report(1, health(40)).unwrap();
    w.wait(15_000_000);
    assert!(matches!(
        extra.report(1, health(15)),
        Err(ref e) if e.code() == "HOST_OBSERVATION_CAPACITY"));
    worth_query_ops::OpsHome::new(&w.home)
        .governance()
        .deactivate_principal(w.worker.principal())
        .unwrap();
    assert_eq!(extra.report(1, health(15)).unwrap(), ReportStatus::Accepted);
    assert_eq!(
        w.planner.report(1, health(40)).unwrap(),
        ReportStatus::Duplicate
    );
    w.home
        .govern(|tx| tx.set_principal(b"worker", true))
        .unwrap();
    assert_eq!(w.read(), ObservedValue::Absent);
    worth_query_ops::OpsHome::new(&w.home)
        .governance()
        .deactivate_principal(extra.principal())
        .unwrap();
    assert_eq!(
        w.worker.report(1, health(1)).unwrap(),
        ReportStatus::Accepted
    );
    // Even with no intervening pressure the previous registration is over.
    worth_query_ops::OpsHome::new(&w.home)
        .governance()
        .deactivate_principal(w.worker.principal())
        .unwrap();
    w.home
        .govern(|tx| tx.set_principal(b"worker", true))
        .unwrap();
    assert_eq!(w.read(), ObservedValue::Absent);
}

#[test]
fn fast_forward_keeps_live_reports_and_stale_floors_until_undo_or_redo() {
    let w = World::new();
    let source = w.planner.branches().create("source").unwrap();
    w.planner.branches().switch(source).unwrap();
    w.planner
        .act(Run::fresh(Assign {
            op: AssignOp::SetAllocated {
                row: w.row,
                value: 7,
            },
        }))
        .and_then(Acted::executed)
        .unwrap();
    let target = w.planner.pin().unwrap().commit();
    w.planner.branches().switch(MAIN).unwrap();
    assert_ne!(w.planner.pin().unwrap().commit(), target);
    w.worker.report(9, health(7)).unwrap();
    w.wait(15_000_000);
    w.worker.report(2, Label(text("live"))).unwrap();
    let label = || w.planner.observed::<Label>(w.row.id()).unwrap();
    let live = label();
    let stale = w.read();
    assert!(matches!(live, ObservedValue::Fresh { .. }));
    assert!(matches!(stale, ObservedValue::Stale { .. }));
    w.planner
        .branches()
        .merge_branch(source, None, None)
        .unwrap();
    assert_eq!(w.planner.pin().unwrap().commit(), target);
    assert_eq!(label(), live);
    assert_eq!(
        w.worker.report(3, health(3)).unwrap(),
        ReportStatus::Superseded
    );
    assert_eq!(w.read(), stale);
    w.planner
        .history()
        .undo(&w.planner.branch_head().unwrap())
        .unwrap();
    assert_eq!(label(), ObservedValue::Absent);
    assert_eq!(w.read(), ObservedValue::Absent);
    assert_eq!(
        w.worker.report(1, health(1)).unwrap(),
        ReportStatus::Accepted
    );
    w.planner
        .history()
        .redo(&w.planner.branch_head().unwrap())
        .unwrap();
    assert_eq!(w.read(), ObservedValue::Absent);
}
