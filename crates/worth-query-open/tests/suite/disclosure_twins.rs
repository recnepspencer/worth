//! S8: a row the reader may not see answers exactly as a row that does
//! not exist, and fields the reader may not see are withheld; the rows a
//! snapshot counts as disclosed never move with rows it may not see.

use worth_query_decl::lowering::Disclosed;
use worth_query_host::{Acted, Run, SnapshotRead};
use worth_query_ops::PinnedSnapshotOpsExt;

use super::fixture::{
    editor_home, entrant, principal, text, CadOp, CadOps, DeletePart, EditCad, InsertPart,
    PartsAtX, PartsByName, EDITED_ELSEWHERE, VIEWER,
};

#[test]
fn batch_projects_visible_fields_without_revealing_hidden_values() {
    use super::fixture::Part;
    use worth_query_decl::WorthProjection;
    use worth_query_ops::OpsReadExt;
    #[derive(WorthProjection, Debug)]
    #[worth(of = Part)]
    struct Offered {
        x: i64,
        cost: Disclosed<i64>,
        y: i64,
    }
    #[derive(WorthProjection, Debug)]
    #[worth(of = Part)]
    struct Required {
        cost: i64,
    }
    let (home, editor) = editor_home();
    let (part, _) = editor
        .act(Run::fresh(InsertPart {
            scope: None,
            name: text("bracket"),
            x: 3,
            y: 4,
        }))
        .and_then(Acted::executed)
        .unwrap();
    let viewer = home.session(principal(&home, "viewer", VIEWER)).unwrap();
    let batch = || {
        let pin = viewer.pin().unwrap();
        let rows = pin.project_many::<Offered>(&[part]).unwrap();
        let [(id, row)] = rows.as_slice() else {
            panic!("missing row")
        };
        assert_eq!(
            (*id, row.x, &row.cost, row.y),
            (part, 3, &Disclosed::Withheld, 4)
        );
        assert_eq!(
            pin.project_many::<Required>(&[part])
                .unwrap_err()
                .withheld_field(),
            Some("cost")
        );
        let mut bytes = id.id().to_le_bytes().to_vec();
        bytes.extend(row.x.to_le_bytes());
        match row.cost {
            Disclosed::Withheld => bytes.push(0),
            Disclosed::Absent => bytes.push(1),
            Disclosed::Present(cost) => {
                bytes.push(2);
                bytes.extend(cost.to_le_bytes());
            }
        }
        bytes.extend(row.y.to_le_bytes());
        bytes
    };
    let before = batch();
    editor
        .act(Run::fresh(EditCad {
            batch: CadOps {
                ops: vec![CadOp::SetPartCost { part, cost: 47 }],
            },
        }))
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(
        editor
            .pin()
            .unwrap()
            .project::<Required>(part)
            .unwrap()
            .cost,
        47
    );
    assert_eq!(before, batch());
}

#[test]
fn sensitive_fields_are_withheld_from_a_plain_reader() {
    let (home, editor) = editor_home();
    let (bracket, _) = editor
        .act(Run::fresh(crate::suite::fixture::InsertPart {
            scope: None,
            name: crate::suite::fixture::text("bracket"),
            x: 3,
            y: 4,
        }))
        .and_then(Acted::executed)
        .unwrap();
    let viewer = home.session(principal(&home, "viewer", VIEWER)).unwrap();
    let seen = viewer.pin().unwrap().view(bracket).unwrap();
    assert_eq!(seen.x, 3);
    assert_eq!(seen.cost, Disclosed::Withheld);
    assert_eq!(
        editor.pin().unwrap().view(bracket).unwrap().cost.present(),
        Some(30)
    );
}

#[test]
fn an_ungranted_reader_cannot_tell_a_hidden_row_from_an_absent_one() {
    let (home, editor) = editor_home();
    let (bracket, _) = editor
        .act(Run::fresh(crate::suite::fixture::InsertPart {
            scope: None,
            name: crate::suite::fixture::text("bracket"),
            x: 3,
            y: 4,
        }))
        .and_then(Acted::executed)
        .unwrap();
    let (gone, _) = editor
        .act(Run::fresh(crate::suite::fixture::InsertPart {
            scope: None,
            name: crate::suite::fixture::text("gone"),
            x: 1,
            y: 1,
        }))
        .and_then(Acted::executed)
        .unwrap();
    editor
        .act(Run::fresh(DeletePart { part: gone }))
        .and_then(Acted::executed)
        .unwrap();
    let stranger = home.session(entrant(&home, "stranger")).unwrap();
    let hidden = stranger
        .pin()
        .unwrap()
        .view(bracket)
        .map(|_| ())
        .unwrap_err();
    let absent = stranger.pin().unwrap().view(gone).map(|_| ()).unwrap_err();
    assert!(matches!(hidden, ref __e if __e.not_found() == Some(bracket.id())));
    assert!(matches!(absent, ref __e if __e.not_found() == Some(gone.id())));
    assert!(!stranger.pin().unwrap().exists(bracket).unwrap());
    assert!(!stranger.pin().unwrap().exists(gone).unwrap());
    let write = stranger
        .act(Run::fresh(crate::suite::fixture::SetPartX {
            part: bracket,
            x: 9,
        }))
        .and_then(Acted::executed)
        .map(|_| ())
        .unwrap_err();
    assert!(matches!(write, ref e if e.category() == worth_query_host::ErrorKind::NotFound));
}

#[test]
fn an_absent_field_and_a_withheld_one_answer_apart() {
    let (home, editor) = editor_home();
    let (res, _) = editor
        .act(Run::fresh(EditCad {
            batch: CadOps {
                ops: vec![CadOp::InsertVault {
                    scope: None,
                    label: text("v"),
                }],
            },
        }))
        .and_then(Acted::executed)
        .unwrap();
    let empty = res.vaults[0];
    let viewer = home.session(principal(&home, "viewer", VIEWER)).unwrap();
    // The editor reads sensitive fields: an unset one is absent.
    let seen = editor.pin().unwrap().view(empty).unwrap();
    assert_eq!(seen.drawing, Disclosed::Absent);
    // The viewer may not: unset or not, it is withheld.
    let seen = viewer.pin().unwrap().view(empty).unwrap();
    assert_eq!(seen.drawing, Disclosed::Withheld);
    assert_eq!(seen.label, text("v"));
}

/// The rows a viewer's two queries (a scan of every part, and parts at
/// `x = 3` through the ordered index on `x`) disclose to it, in a world
/// with `hidden` more parts at `x = 3` in a partition it may not see.
fn rows_disclosed_with(hidden: usize) -> u64 {
    let (home, editor) = editor_home();
    let mut ops = vec![
        CadOp::InsertPart {
            scope: None,
            name: text("bracket"),
            x: 3,
            y: 4,
            cost: None,
            notes: None,
        },
        CadOp::InsertPart {
            scope: None,
            name: text("brace"),
            x: 5,
            y: 1,
            cost: None,
            notes: None,
        },
    ];
    for at in 0..hidden {
        ops.push(CadOp::InsertPart {
            scope: Some(EDITED_ELSEWHERE[0].get()),
            name: text(&format!("hidden {at}")),
            x: 3,
            y: 9,
            cost: None,
            notes: None,
        });
    }
    editor
        .act(Run::fresh(EditCad {
            batch: CadOps { ops },
        }))
        .and_then(Acted::executed)
        .unwrap();
    let viewer = home.session(principal(&home, "viewer", VIEWER)).unwrap();
    let pin = viewer.pin().unwrap();
    assert_eq!(pin.query(PartsByName).unwrap().rows().len(), 2);
    assert_eq!(pin.query(PartsAtX { x: 3 }).unwrap().rows().len(), 1);
    pin.rows_projected()
}

#[test]
fn a_readers_disclosed_row_count_is_alike_however_many_rows_it_may_not_see() {
    let alone = rows_disclosed_with(0);
    assert!(alone > 0, "the index disclosed the part it found");
    assert_eq!(rows_disclosed_with(4), alone);
}

#[test]
fn supplier_displays_have_equal_wakes_frames_and_boundaries() {
    use super::live_frames::install;
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    };
    use worth_query_host::DisplayFrame;
    let world = |hidden| {
        let (home, s) = editor_home();
        let reader = home.session(principal(&home, "supplier", VIEWER)).unwrap();
        let mut d = reader.live_display().unwrap();
        let wakes = Arc::new(AtomicUsize::default());
        let n = wakes.clone();
        d.on_dirty(move || {
            n.fetch_add(1, Ordering::Relaxed);
        })
        .unwrap();
        install(&mut d);
        if hidden {
            s.act(Run::fresh(InsertPart {
                scope: Some(EDITED_ELSEWHERE[0].get()),
                name: text("private"),
                x: 1,
                y: 1,
            }))
            .and_then(Acted::executed)
            .unwrap();
        }
        let quiet = matches!(d.poll().unwrap(), DisplayFrame::Quiet);
        (quiet, wakes.load(Ordering::Relaxed), d.next_wake().unwrap())
    };
    let empty = world(false);
    assert_eq!(empty, (true, 0, None));
    assert_eq!(world(true), empty);
}

#[test]
fn a_withheld_piece_has_uniform_standing_and_gate_answer() {
    use super::fixture::{datums::*, grant, seeded, OWNER};
    use worth_query_decl::ScopeKey;
    use worth_query_host::{GrantTarget, MAIN};
    use worth_query_open::RamDisk;

    let observe = |retire: bool| {
        let home = open(&RamDisk::new());
        let (s, drawing) = drawing(&home);
        s.branches().switch(MAIN).unwrap();
        let secret = ScopeKey::derived("private", b"part");
        grant(
            &home,
            ("private", s.principal()),
            OWNER,
            GrantTarget::Scope(secret),
        );
        let hidden = seeded(&home, || {
            let hidden = edit(
                &s,
                Edit {
                    batch: PickOps {
                        ops: vec![PickOp::SplitWithSecretFace {
                            secret: secret.get(),
                            parent_bytes: drawing.parent.id().to_bytes(),
                            left: drawing.left,
                        }],
                    },
                },
            )
            .unwrap()
            .faces[0];
            if retire {
                edit(&s, DeleteFace { face: hidden }).unwrap();
            }
            hidden
        });
        let supplier = home.session(principal(&home, "supplier", OWNER)).unwrap();
        assert!(!supplier.pin().unwrap().exists(hidden).unwrap());
        let state = drawing.state(&supplier);
        assert_eq!(state, worth_query_decl::NameStanding::Unresolved);
        let refusal = edit(
            &supplier,
            SetModelRevision {
                model: drawing.model,
                revision: 2,
            },
        )
        .unwrap_err();
        assert_eq!(refusal.spec().gate_subject, Some(drawing.datum.id()));
        assert_eq!(refusal.spec().gate_reason, Some("broken_reference"));
        (
            state,
            format!("{refusal:?} | {refusal} | {:?}", refusal.spec()),
        )
    };
    assert_eq!(observe(false), observe(true));
}
