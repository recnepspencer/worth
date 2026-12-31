//! Two writers on one branch head: the spine rebases a commit whose reads
//! (row visibility and every declared invariant's scope among them) the
//! other commit left alone, so disjoint writes both land on the first
//! attempt; a commit whose reads moved runs again on the new head, where
//! a write to the same row lands after the other and a declared invariant
//! the two break together refuses the second.

use worth_query_ops::OpsCommittedExt;

use worth_query_decl::EntityRef;
use worth_query_host::{Acted, Run, Session, SnapshotRead};
use worth_query_open::{RamDisk, RamMedia};

use super::fixture::{
    config, open_on_with_hooks, principal, text, Cad, CadHooks, CadOp, CadOps, DeletePart, EditCad,
    Part, EDITOR,
};

/// An editor's two sessions on one home, with two plates on `main`.
fn two_writers() -> (
    CadHooks,
    Session<Cad>,
    Session<Cad>,
    EntityRef<Part>,
    EntityRef<Part>,
) {
    let hooks = CadHooks::default();
    let home = open_on_with_hooks(RamMedia::new(&RamDisk::new()), config(), hooks.clone());
    let first = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let second = home.session(first.principal()).unwrap();
    let (res, _) = first
        .act(Run::fresh(EditCad {
            batch: CadOps {
                ops: vec![
                    CadOp::InsertPart {
                        scope: None,
                        name: text("left"),
                        x: 0,
                        y: 0,
                        cost: None,
                        notes: None,
                    },
                    CadOp::InsertPart {
                        scope: None,
                        name: text("right"),
                        x: 0,
                        y: 0,
                        cost: None,
                        notes: None,
                    },
                ],
            },
        }))
        .and_then(Acted::executed)
        .unwrap();
    (hooks, first, second, res.parts[0], res.parts[1])
}

#[test]
fn disjoint_writes_racing_for_one_head_both_land_on_the_first_attempt() {
    let (hooks, first, second, left, right) = two_writers();
    hooks.arm_step(move |attempt| {
        if attempt == 1 {
            second
                .act(Run::fresh(crate::suite::fixture::SetPartX {
                    part: right,
                    x: 7,
                }))
                .and_then(Acted::executed)
                .unwrap();
        }
    });
    let (_, committed) = first
        .act(Run::fresh(EditCad {
            batch: CadOps {
                ops: vec![CadOp::FireStep, CadOp::SetPartX { part: left, x: 5 }],
            },
        }))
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
    let (hooks, first, second, left, _) = two_writers();
    hooks.arm_step(move |attempt| {
        if attempt == 1 {
            second
                .act(Run::fresh(crate::suite::fixture::SetPartX {
                    part: left,
                    x: 7,
                }))
                .and_then(Acted::executed)
                .unwrap();
        }
    });
    let (_, committed) = first
        .act(Run::fresh(EditCad {
            batch: CadOps {
                ops: vec![CadOp::FireStep, CadOp::SetPartY { part: left, y: 5 }],
            },
        }))
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(committed.attempts(), 2);
    let row = first.pin().unwrap().view(left).unwrap();
    assert_eq!((row.x, row.y), (7, 5), "the rerun wrote over the new head");
}

#[test]
fn two_writes_that_break_a_scoped_invariant_together_refuse_the_second() {
    let (hooks, first, second, plate, _) = two_writers();
    hooks.arm_step(move |attempt| {
        if attempt == 1 {
            second
                .act(Run::fresh(EditCad {
                    batch: CadOps {
                        ops: vec![CadOp::InsertHole {
                            scope: None,
                            part: plate,
                            slot: 1,
                            depth: 60,
                        }],
                    },
                }))
                .and_then(Acted::executed)
                .unwrap();
        }
    });
    let drilled = first
        .act(Run::fresh(EditCad {
            batch: CadOps {
                ops: vec![
                    CadOp::FireStep,
                    CadOp::InsertHole {
                        scope: None,
                        part: plate,
                        slot: 2,
                        depth: 60,
                    },
                ],
            },
        }))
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
    let (hooks, first, second, left, _) = two_writers();
    hooks.arm_step(move |attempt| {
        if attempt == 1 {
            second
                .act(Run::fresh(DeletePart { part: left }))
                .and_then(Acted::executed)
                .unwrap();
        }
    });
    let refused = first
        .act(Run::fresh(EditCad {
            batch: CadOps {
                ops: vec![CadOp::FireStep, CadOp::SetPartX { part: left, x: 5 }],
            },
        }))
        .and_then(Acted::executed);
    assert!(
        matches!(refused, Err(ref __e) if __e.not_found() == Some(left.id())),
        "{refused:?}"
    );
}
