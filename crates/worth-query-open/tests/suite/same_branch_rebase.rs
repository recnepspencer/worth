//! Two writers on one branch head: the spine rebases a commit whose reads
//! (row visibility and every declared invariant's scope among them) the
//! other commit left alone, so disjoint writes both land on the first
//! attempt; a commit whose reads moved runs again on the new head, where
//! a write to the same row lands after the other and a declared invariant
//! the two break together refuses the second.

use std::cell::Cell;
use worth_query_ops::OpsCommittedExt;

use worth_query_decl::EntityRef;
use worth_query_host::{Acted, Run, Session, SnapshotRead};

use super::fixture::{editor_home, part, Cad, Edit, Hole, Part};

/// An editor's two sessions on one home, with two plates on `main`.
fn two_writers() -> (Session<Cad>, Session<Cad>, EntityRef<Part>, EntityRef<Part>) {
    let (home, first) = editor_home();
    let second = home.session(first.principal()).unwrap();
    let ((left, right), _) = first
        .act(Run::fresh(first.principal(), Edit {}), |w, _| {
            Ok((
                w.insert(part("left", 0, 0))?,
                w.insert(part("right", 0, 0))?,
            ))
        })
        .and_then(Acted::executed)
        .unwrap();
    (first, second, left, right)
}

/// Runs `inside` once, on the first attempt of the batch it is called from.
fn once(fired: &Cell<bool>, inside: impl FnOnce()) {
    if !fired.replace(true) {
        inside();
    }
}

#[test]
fn disjoint_writes_racing_for_one_head_both_land_on_the_first_attempt() {
    let (first, second, left, right) = two_writers();
    let fired = Cell::new(false);
    let (_, committed) = first
        .act(Run::fresh(first.principal(), Edit {}), |w, _| {
            once(&fired, || {
                second
                    .act(Run::fresh(second.principal(), Edit {}), |w, _| {
                        w.set(right, Part::X, 7)
                    })
                    .and_then(Acted::executed)
                    .unwrap();
            });
            w.set(left, Part::X, 5)
        })
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(committed.attempts(), 1, "rebased, not rerun");
    let pinned = first.pin().unwrap();
    assert_eq!(pinned.commit(), committed.commit().unwrap());
    assert_eq!(
        (pinned.view(left).unwrap().x, pinned.view(right).unwrap().x),
        (5, 7)
    );
}

#[test]
fn a_write_racing_another_on_the_same_row_runs_again_on_the_new_head() {
    let (first, second, left, _) = two_writers();
    let fired = Cell::new(false);
    let (_, committed) = first
        .act(Run::fresh(first.principal(), Edit {}), |w, _| {
            once(&fired, || {
                second
                    .act(Run::fresh(second.principal(), Edit {}), |w, _| {
                        w.set(left, Part::X, 7)
                    })
                    .and_then(Acted::executed)
                    .unwrap();
            });
            w.set(left, Part::Y, 5)
        })
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(committed.attempts(), 2);
    let row = first.pin().unwrap().view(left).unwrap();
    assert_eq!((row.x, row.y), (7, 5), "the rerun wrote over the new head");
}

#[test]
fn two_writes_that_break_a_scoped_invariant_together_refuse_the_second() {
    let (first, second, plate, _) = two_writers();
    let fired = Cell::new(false);
    let drilled = first
        .act(Run::fresh(first.principal(), Edit {}), |w, _| {
            once(&fired, || {
                second
                    .act(Run::fresh(second.principal(), Edit {}), |w, _| {
                        w.insert_owned(plate, Hole { slot: 1, depth: 60 })
                    })
                    .and_then(Acted::executed)
                    .unwrap();
            });
            w.insert_owned(plate, Hole { slot: 2, depth: 60 })
        })
        .and_then(Acted::executed);
    match drilled {
        Err(ref e) if e.invariant().is_some() => {
            let v = e.invariant().unwrap();
            assert_eq!(v.rule(), "cad.drill_budget");
            assert!(v.message().contains("120"), "{}", v.message());
        }
        other => panic!("expected the drill budget to refuse, got {other:?}"),
    }
}

#[test]
fn a_write_to_a_row_deleted_meanwhile_refuses_as_absent() {
    let (first, second, left, _) = two_writers();
    let fired = Cell::new(false);
    let refused = first
        .act(Run::fresh(first.principal(), Edit {}), |w, _| {
            once(&fired, || {
                second
                    .act(Run::fresh(second.principal(), Edit {}), |w, _| {
                        w.delete(left)
                    })
                    .and_then(Acted::executed)
                    .unwrap();
            });
            w.set(left, Part::X, 5)
        })
        .and_then(Acted::executed);
    assert!(
        matches!(refused, Err(ref __e) if __e.not_found() == Some(left.id())),
        "{refused:?}"
    );
}
