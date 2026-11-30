//! A fragment member is not an authority: each removal also needs the access
//! its operation installed.
use worth_query_host::facade::primary_graph::WorthQueryApplicationAttemptDenialKind as Refusal;

use super::note::{NoteStep, RetireNote, RetireNoteUncovered};
use super::program::LENGTH;
use super::schema::*;
use super::{refused_write, Sketch};

fn linked(sketch: &Sketch) -> Vec<NoteView> {
    let rows = sketch
        .session()
        .query(ReadDimension { dimension: LENGTH })
        .expect("the owner reads the dimension");
    rows[0].notes.clone()
}

fn seeded_note() -> NoteView {
    NoteView {
        id: LENGTH,
        remark: Some("check".to_owned()),
        style: None,
    }
}

#[test]
fn each_removal_refuses_without_its_own_installed_access() {
    let sketch = Sketch::open();
    for step in [NoteStep::RemoveRemark, NoteStep::Unlink, NoteStep::Delete] {
        let denial = sketch
            .session()
            .run(RetireNoteUncovered {
                dimension: LENGTH,
                note: LENGTH,
                step,
            })
            .expect_err("the operation declares no removal");
        assert_eq!(refused_write(&denial).kind(), Refusal::UndeclaredEffect);
        assert_eq!(linked(&sketch), [seeded_note()]);
    }
}

#[test]
fn each_removal_commits_under_its_installed_access() {
    let sketch = Sketch::open();
    let retire = |step| {
        sketch
            .session()
            .run(RetireNote {
                dimension: LENGTH,
                note: LENGTH,
                step,
            })
            .unwrap_or_else(|denial| panic!("{step:?}: {denial:?}"))
    };
    let note = || sketch.session().query(ReadNote { note: LENGTH });

    retire(NoteStep::RemoveRemark);
    let bare = NoteView {
        remark: None,
        ..seeded_note()
    };
    assert_eq!(linked(&sketch), [bare.clone()]);

    retire(NoteStep::Unlink);
    assert_eq!(linked(&sketch), []);
    assert_eq!(note().unwrap(), [bare], "unlinking keeps the note");

    retire(NoteStep::Delete);
    assert!(note().map_or(true, |rows| rows.is_empty()));
}
