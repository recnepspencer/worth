//! Walks, reachability and persistent names through the reader's
//! disclosure.

use worth_query_ops::OpsReadExt;
mod resolution_failures;

use worth_query_decl::lowering::EdgeDirection;
use worth_query_host::{Acted, NameSelection, ResolvedName, Run, SnapshotRead};
use worth_query_ops::WalkLimit;

use super::fixture::{editor_home, entrant, text, Attached, CadOp, CadOps, EditCad};

#[test]
fn walks_and_reachability_follow_declared_relations() {
    let (home, editor) = editor_home();
    let res = editor
        .act(Run::fresh(EditCad {
            batch: CadOps {
                ops: vec![
                    CadOp::InsertPart {
                        scope: None,
                        name: text("a"),
                        x: 1,
                        y: 1,
                        cost: None,
                        notes: None,
                    },
                    CadOp::InsertPart {
                        scope: None,
                        name: text("b"),
                        x: 2,
                        y: 2,
                        cost: None,
                        notes: None,
                    },
                    CadOp::InsertPart {
                        scope: None,
                        name: text("c"),
                        x: 3,
                        y: 3,
                        cost: None,
                        notes: None,
                    },
                ],
            },
        }))
        .and_then(Acted::executed)
        .unwrap()
        .0;
    let (a, b, c) = (res.parts[0], res.parts[1], res.parts[2]);
    editor
        .act(Run::fresh(EditCad {
            batch: CadOps {
                ops: vec![
                    CadOp::RelateAttached { from: a, to: b },
                    CadOp::RelateAttached { from: b, to: c },
                ],
            },
        }))
        .and_then(Acted::executed)
        .unwrap();
    let pin = editor.pin().unwrap();
    let walked = pin
        .walk::<Attached>(a, EdgeDirection::Out, WalkLimit::UNBOUNDED)
        .unwrap();
    let reached: Vec<_> = walked
        .steps()
        .iter()
        .map(|(at, row)| (*at, row.entity()))
        .collect();
    assert_eq!(reached, [(0, a.id()), (1, b.id()), (2, c.id())]);
    let reverse = pin
        .walk::<Attached>(c, EdgeDirection::Out, WalkLimit::new(3, 3))
        .unwrap();
    assert!(!reverse.truncated() && reverse.rows().all(|r| r.entity() != a.id()));
    let cycle = editor
        .act(Run::fresh(crate::suite::fixture::EditCad {
            batch: crate::suite::fixture::CadOps {
                ops: vec![crate::suite::fixture::CadOp::RelateAttached { from: c, to: a }],
            },
        }))
        .and_then(Acted::executed);
    assert!(cycle.is_err(), "the relation is declared acyclic");
    let stranger = home.session(entrant(&home, "stranger")).unwrap();
    assert!(stranger
        .pin()
        .unwrap()
        .walk::<Attached>(a, EdgeDirection::Out, WalkLimit::new(3, 3))
        .unwrap()
        .steps()
        .is_empty());
}

#[test]
fn unnamed_rows_resolve_no_name() {
    let (_home, editor) = editor_home();
    let (a, _) = editor
        .act(Run::fresh(crate::suite::fixture::InsertPart {
            scope: None,
            name: crate::suite::fixture::text("a"),
            x: 1,
            y: 1,
        }))
        .and_then(Acted::executed)
        .unwrap();
    assert!(editor.pin().unwrap().name_of(a.id()).unwrap().is_none());
    let _ = (
        NameSelection::Exact,
        std::marker::PhantomData::<ResolvedName<u8>>,
    );
}

#[test]
fn a_mount_needs_a_holder_from_its_creation_to_its_last_edge() {
    let (_home, editor) = editor_home();
    let unheld = editor
        .act(Run::fresh(EditCad {
            batch: CadOps {
                ops: vec![CadOp::InsertMount {
                    scope: None,
                    label: text("m"),
                }],
            },
        }))
        .and_then(Acted::executed);
    assert!(
        format!("{unheld:?}").contains("MinReachability"),
        "{unheld:?}"
    );
    let (res, _) = editor
        .act(Run::fresh(EditCad {
            batch: CadOps {
                ops: vec![
                    CadOp::InsertPart {
                        scope: None,
                        name: text("b"),
                        x: 2,
                        y: 2,
                        cost: None,
                        notes: None,
                    },
                    CadOp::InsertPart {
                        scope: None,
                        name: text("a"),
                        x: 1,
                        y: 1,
                        cost: None,
                        notes: None,
                    },
                    CadOp::InsertMountHeldByLast { label: text("m") },
                ],
            },
        }))
        .and_then(Acted::executed)
        .unwrap();
    let (spare, holder, held) = (res.parts[0], res.parts[1], res.mounts[0]);
    let handed_over = editor
        .act(Run::fresh(crate::suite::fixture::EditCad {
            batch: crate::suite::fixture::CadOps {
                ops: vec![
                    crate::suite::fixture::CadOp::RelateHolds {
                        part: spare,
                        mount: held,
                    },
                    crate::suite::fixture::CadOp::UnrelateHolds {
                        part: holder,
                        mount: held,
                    },
                ],
            },
        }))
        .and_then(Acted::executed);
    handed_over.unwrap();
    let dropped = editor
        .act(Run::fresh(crate::suite::fixture::EditCad {
            batch: crate::suite::fixture::CadOps {
                ops: vec![crate::suite::fixture::CadOp::UnrelateHolds {
                    part: spare,
                    mount: held,
                }],
            },
        }))
        .and_then(Acted::executed);
    assert!(
        format!("{dropped:?}").contains("MinReachability"),
        "{dropped:?}"
    );
}

#[test]
fn target_changes_refresh_an_unchanged_datum() {
    use super::fixture::datums::*;
    use worth_query_decl::NameStanding::{Choose, Live};
    let home = open(&worth_query_open::RamDisk::new());
    let (s, drawing) = drawing(&home);
    let before = s.pin().unwrap();
    assert_eq!(drawing.state(&s), Live);
    drawing.split(&s);
    assert_eq!(drawing.state(&s), Choose);
    drawing.unrelated(&s);
    assert_eq!(drawing.state(&s), Choose);
    assert_eq!(before.view(drawing.datum).unwrap().state, Live);
}

#[test]
fn recreating_the_same_shape_does_not_reanimate_a_retired_name() {
    use super::fixture::datums::*;
    let home = open(&worth_query_open::RamDisk::new());
    let (s, drawing) = drawing(&home);
    edit(
        &s,
        Edit {
            batch: PickOps {
                ops: vec![PickOp::DeleteAndReplaceNamedRoot {
                    root: drawing.root,
                    model: drawing.model,
                }],
            },
        },
    )
    .unwrap();
    // Retirement retains the exact owner, even after the native edge is gone.
    assert_eq!(drawing.state(&s), worth_query_decl::NameStanding::Retired);
}

#[test]
fn a_verified_name_of_another_scheme_cannot_satisfy_a_typed_pick() {
    use super::fixture::datums::*;
    use worth_query_decl::NameStanding;
    let home = open(&worth_query_open::RamDisk::new());
    let (s, drawing) = drawing(&home);
    let name = edit(
        &s,
        Edit {
            batch: PickOps {
                ops: vec![PickOp::NameEdgeAndVerifyMismatch { face: drawing.left }],
            },
        },
    )
    .unwrap()
    .names[0];
    assert_eq!(
        s.pin()
            .unwrap()
            .resolve_name(name, NameSelection::Exact)
            .unwrap(),
        ResolvedName::Exact(drawing.left.id())
    );
    assert_eq!(drawing.state(&s), NameStanding::Live);
}
