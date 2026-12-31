//! S8: a row the reader may not see answers exactly as a row that does
//! not exist, and fields the reader may not see are withheld; the rows a
//! snapshot counts as disclosed never move with rows it may not see.

use worth_query_decl::lowering::Disclosed;
use worth_query_host::{Acted, Run, SnapshotRead};
use worth_query_ops::OpsDraftAdvancedExt;
use worth_query_ops::PinnedSnapshotOpsExt;

use super::fixture::{
    editor_home, entrant, part, principal, text, Edit, Part, PartsAtX, PartsByName, Vault,
    EDITED_ELSEWHERE, VIEWER,
};

#[test]
fn sensitive_fields_are_withheld_from_a_plain_reader() {
    let (home, editor) = editor_home();
    let (bracket, _) = editor
        .act(Run::fresh(editor.principal(), Edit {}), |w, _| {
            w.insert(part("bracket", 3, 4))
        })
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
        .act(Run::fresh(editor.principal(), Edit {}), |w, _| {
            w.insert(part("bracket", 3, 4))
        })
        .and_then(Acted::executed)
        .unwrap();
    let (gone, _) = editor
        .act(Run::fresh(editor.principal(), Edit {}), |w, _| {
            w.insert(part("gone", 1, 1))
        })
        .and_then(Acted::executed)
        .unwrap();
    editor
        .act(Run::fresh(editor.principal(), Edit {}), |w, _| {
            w.delete(gone)
        })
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
        .act(Run::fresh(stranger.principal(), Edit {}), |w, _| {
            w.set(bracket, Part::X, 9)
        })
        .and_then(Acted::executed)
        .map(|_| ())
        .unwrap_err();
    assert!(matches!(write, ref e if e.category() == worth_query_host::ErrorKind::NotFound));
}

#[test]
fn an_absent_field_and_a_withheld_one_answer_apart() {
    let (home, editor) = editor_home();
    let vault = |drawing| Vault {
        label: text("v"),
        pin: None,
        drawing,
    };
    let (empty, _) = editor
        .act(Run::fresh(editor.principal(), Edit {}), |w, _| {
            w.insert(vault(None))
        })
        .and_then(Acted::executed)
        .unwrap();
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
    editor
        .act(Run::fresh(editor.principal(), Edit {}), |w, _| {
            w.insert(part("bracket", 3, 4))?;
            w.insert(part("brace", 5, 1))?;
            for at in 0..hidden {
                (w.in_scope(EDITED_ELSEWHERE[0])).insert(part(&format!("hidden {at}"), 3, 9))?;
            }
            Ok(())
        })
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
            s.act(Run::fresh(s.principal(), Edit {}), |w, _| {
                w.in_scope(EDITED_ELSEWHERE[0])
                    .insert(part("private", 1, 1))
            })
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
            let hidden = edit(&s, |d| {
                let model = d.in_scope(secret).insert(Model { revision: 0 })?;
                let hidden = d.insert(Face { model, area: 4 })?;
                d.split_entity::<Faces, _>(
                    drawing.parent,
                    Role::Side,
                    &[
                        (Side { index: 1 }, drawing.left),
                        (Side { index: 2 }, hidden),
                    ],
                )?;
                Ok(hidden)
            })
            .unwrap();
            if retire {
                edit(&s, |d| d.delete(hidden)).unwrap();
            }
            hidden
        });
        let supplier = home.session(principal(&home, "supplier", OWNER)).unwrap();
        assert!(!supplier.pin().unwrap().exists(hidden).unwrap());
        let state = drawing.state(&supplier);
        assert_eq!(state, worth_query_decl::NameStanding::Unresolved);
        let refusal = edit(&supplier, |d| d.set(drawing.model, Model::REVISION, 2)).unwrap_err();
        assert_eq!(refusal.spec().gate_subject, Some(drawing.datum.id()));
        assert_eq!(refusal.spec().gate_reason, Some("broken_reference"));
        (
            state,
            format!("{refusal:?} | {refusal} | {:?}", refusal.spec()),
        )
    };
    assert_eq!(observe(false), observe(true));
}
