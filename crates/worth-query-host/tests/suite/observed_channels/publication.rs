//! Interleave changes inside the action, after its transaction opened.
use worth_query_host::{Error, GrantTarget, ReportStatus, Run};

use super::{health, Assign, Health, Label, Worker, World, KEYED};
use crate::suite::fixture::{text, SCOPE};

#[test]
fn a_draft_cannot_disclose_reports_arriving_after_read_revocation() {
    let w = World::new();
    let governance = w.home.governance();
    let mut disclosed = false;
    let result = w
        .planner
        .act::<Assign, _>(Run::Fresh, w.row.id(), None, |draft| {
            governance.revoke(GrantTarget::Scope(SCOPE), governance.grant_id(b"planner"))?;
            w.worker.report(1, health(20))?;
            draft.require_fresh::<Health>(w.row.id())?;
            disclosed = true;
            Ok(())
        });
    assert!(!disclosed, "a refusal at commit would be too late");
    assert!(matches!(result, Err(Error::NotFound(_))));
}

#[test]
fn even_an_action_without_writes_must_not_return_an_expired_decision() {
    let w = World::new();
    w.worker.report(1, health(20)).unwrap();
    let result = w
        .planner
        .act::<Assign, _>(Run::Fresh, w.row.id(), None, |draft| {
            let value = draft.require_fresh::<Health>(w.row.id())?;
            w.wait(15_000_000);
            Ok(value)
        });
    assert!(
        matches!(result, Err(Error::ObservationUnavailable)),
        "{result:?}"
    );
}

#[test]
fn missing_expired_and_superseded_inputs_cannot_publish_a_decision() {
    let w = World::new();
    let unavailable = |answer| {
        assert!(
            matches!(answer, Err(Error::ObservationUnavailable)),
            "{answer:?}"
        )
    };
    unavailable(w.assign(Run::Fresh, || panic!("absent")));
    w.worker.report(1, health(30)).unwrap();
    unavailable(w.assign(Run::Fresh, || w.wait(15_000_000)));
    unavailable(w.assign(Run::Fresh, || panic!("stale")));
    w.worker.report(2, health(31)).unwrap();
    // The bytes and deadline are identical. Only the revision changes.
    unavailable(w.assign(KEYED, || {
        assert_eq!(
            w.worker.report(3, health(31)).unwrap(),
            ReportStatus::Accepted
        );
    }));
    assert_eq!(w.planner.pin().unwrap().row(w.row).unwrap().allocated, 0);
    let (_, committed) = w
        .assign(KEYED, || {
            assert_eq!(
                w.worker.report(3, health(31)).unwrap(),
                ReportStatus::Duplicate
            );
        })
        .unwrap()
        .executed()
        .unwrap();
    assert_eq!(committed.lsn(), w.placed + 1);
}

#[test]
fn all_dependencies_must_hold_even_when_read_more_than_once() {
    let w = World::new();
    w.worker.report(1, health(30)).unwrap();
    w.worker.report(1, Label(text("a"))).unwrap();
    let answer = w
        .planner
        .act::<Assign, _>(Run::Fresh, w.row.id(), None, |d| {
            let a = d.require_fresh::<Label>(w.row.id())?;
            let b = d.require_fresh::<Health>(w.row.id())?;
            assert_eq!(a, d.require_fresh::<Label>(w.row.id())?);
            w.wait(10);
            d.set(w.row, Worker::ALLOCATED, b.free_millis)
        });
    assert!(matches!(answer, Err(Error::ObservationUnavailable)));
    assert_eq!(w.planner.pin().unwrap().row(w.row).unwrap().allocated, 0);
}
