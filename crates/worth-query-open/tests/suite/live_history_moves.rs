//! Moving through history keeps a live handle's frames incremental: an
//! undo, a redo and a switch to another branch under an unchanged
//! posture each arrive as the rows that differ between the commit last
//! delivered and the one the session stands on now, never as a reset.
//! Live handles follow the session that opened them onto the branch it
//! switched to.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use worth_query_ops::OpsLiveExt;
use worth_query_ops::OpsSessionExt;

use worth_query_decl::{EntityId, EntityRef};
use worth_query_host::{Acted, ChangeKind, Frame, Pace, RowChange, Run, Session};

use super::fixture::{editor_home, Cad, Part, PartsByName};

fn insert(session: &Session<Cad>, name: &str, x: i64) -> EntityRef<Part> {
    session
        .act(Run::fresh(crate::suite::fixture::InsertPart {
            scope: None,
            name: crate::suite::fixture::text(name),
            x,
            y: 1,
        }))
        .and_then(Acted::executed)
        .unwrap()
        .0
}

fn set_x(session: &Session<Cad>, row: EntityRef<Part>, x: i64) {
    session
        .act(Run::fresh(crate::suite::fixture::SetPartX { part: row, x }))
        .and_then(Acted::executed)
        .unwrap();
}

fn kinds(frame: Frame<u64, Vec<RowChange>>) -> Vec<(EntityId, ChangeKind)> {
    match frame {
        Frame::Delta(changes) => (changes.into_iter())
            .map(|change| (change.entity, change.kind.clone()))
            .collect(),
        other @ (Frame::Reset(_) | Frame::Pending { .. } | Frame::Quiet) => {
            panic!("a move through history is a delta, not {other:?}")
        }
    }
}

fn rows(
    frame: worth_query_host::Frame<
        worth_query_host::QueryPage<Part>,
        Vec<worth_query_host::RowDelta<Part>>,
    >,
) -> Vec<(char, EntityId)> {
    let Frame::Delta(deltas) = frame else {
        panic!("a move through history is a page delta")
    };
    (deltas.into_iter())
        .map(|delta| match delta {
            worth_query_host::RowDelta::Enter { row, .. } => ('+', row.entity()),
            worth_query_host::RowDelta::Update { entity, .. } => ('~', entity),
            worth_query_host::RowDelta::Leave(entity) => ('-', entity),
        })
        .collect()
}

/// Rows both branches hold alike, off the first page and adding nothing
/// to the fold.
const FILLERS: u64 = 64;

fn moved_x() -> ChangeKind {
    ChangeKind::Updated {
        fields: vec![Part::X.id()],
    }
}

#[test]
fn a_change_stream_delivers_undo_redo_and_a_branch_switch_as_deltas() {
    let (home, editor) = editor_home();
    let a = insert(&editor, "a", 1);
    let feature = editor.branches().create("feature").unwrap();
    let elsewhere = home.session(editor.principal()).unwrap();
    elsewhere.branches().switch(feature).unwrap();
    let c = insert(&elsewhere, "c", 3);
    let mut stream = editor.changes().unwrap();
    let woken = Arc::new(AtomicUsize::new(0));
    let counter = woken.clone();
    stream
        .on_dirty(move || {
            counter.fetch_add(1, Ordering::SeqCst);
        })
        .unwrap();

    set_x(&editor, a, 5);
    assert_eq!(kinds(stream.poll().unwrap()), [(a.id(), moved_x())]);
    editor
        .history()
        .undo(&editor.branch_head().unwrap())
        .unwrap();
    assert_eq!(kinds(stream.poll().unwrap()), [(a.id(), moved_x())]);
    editor
        .history()
        .redo(&editor.branch_head().unwrap())
        .unwrap();
    assert_eq!(kinds(stream.poll().unwrap()), [(a.id(), moved_x())]);
    assert_eq!(stream.poll().unwrap(), Frame::Quiet);

    editor.branches().switch(feature).unwrap();
    let mut expected = [(a.id(), moved_x()), (c.id(), ChangeKind::Inserted)];
    expected.sort_by_key(|(entity, _)| *entity);
    assert_eq!(
        kinds(stream.poll().unwrap()),
        expected,
        "the switch delivers what differs between the two heads, in entity order"
    );
    let before = woken.load(Ordering::SeqCst);
    insert(&elsewhere, "d", 4);
    assert!(
        woken.load(Ordering::SeqCst) > before,
        "a commit on the branch switched to wakes the stream"
    );
    assert_eq!(
        kinds(stream.poll().unwrap()).len(),
        1,
        "the stream now follows the branch the session switched to"
    );
}

#[test]
fn a_live_page_delivers_undo_redo_and_a_branch_switch_as_deltas() {
    let (home, editor) = editor_home();
    insert(&editor, "b", 1);
    let d = insert(&editor, "d", 1);
    for filler in 0..FILLERS {
        insert(&editor, &format!("z{filler}"), 0);
    }
    let feature = editor.branches().create("feature").unwrap();
    let elsewhere = home.session(editor.principal()).unwrap();
    elsewhere.branches().switch(feature).unwrap();
    let c = insert(&elsewhere, "c", 3);
    let mut live = editor
        .live(PartsByName, Pace::immediate())
        .unwrap()
        .with_fold(Part::X);
    assert!(matches!(live.poll().unwrap(), Frame::Reset(_)));

    let a = insert(&editor, "a", 7);
    assert_eq!(rows(live.poll().unwrap()), [('-', d.id()), ('+', a.id())]);
    editor
        .history()
        .undo(&editor.branch_head().unwrap())
        .unwrap();
    assert_eq!(rows(live.poll().unwrap()), [('-', a.id()), ('+', d.id())]);
    assert_eq!(live.folded().unwrap().sum, 2, "the undo moved the fold");
    editor
        .history()
        .redo(&editor.branch_head().unwrap())
        .unwrap();
    assert_eq!(rows(live.poll().unwrap()), [('-', d.id()), ('+', a.id())]);
    assert_eq!(live.folded().unwrap().sum, 9);

    editor.branches().switch(feature).unwrap();
    assert_eq!(
        rows(live.poll().unwrap()),
        [('-', a.id()), ('+', c.id())],
        "the feature head's first page holds b and c, not a and b"
    );
    assert_eq!(live.folded().unwrap().sum, 5);
    assert!(
        live.stats().fold_work < FILLERS / 2,
        "the fold re-reduced only the two rows the heads differ in, not all {FILLERS}: {}",
        live.stats().fold_work
    );
}

#[test]
fn undo_redo_offers_a_new_generation_even_at_the_same_commit() {
    use super::live_frames::{install, offered};
    use worth_query_host::{DisplayChange, DisplayFrame};
    let (_home, s) = editor_home();
    insert(&s, "a", 1);
    let mut d = s.live_display().unwrap();
    install(&mut d);
    s.history()
        .undo(d.shown().unwrap().head().position())
        .unwrap();
    s.history().redo(&s.branch_head().unwrap()).unwrap();
    let offer = offered(&mut d);
    let old = d.shown().unwrap();
    assert_eq!(offer.shown().pin().commit(), old.pin().commit());
    assert_ne!(offer.shown().head(), old.head());
    assert!(
        matches!(offer.change(), DisplayChange::Step { rows, edges, .. } if rows.is_empty() && edges.is_empty())
    );
    let other = s.branches().create("other").unwrap();
    s.branches().switch(other).unwrap();
    assert!(matches!(d.poll().unwrap(), DisplayFrame::Withdrawn));
    assert!(d.shown().is_none());
    assert_eq!(offered(&mut d).shown().pin().branch(), other);
}

#[test]
fn a_display_follows_the_new_purpose_after_withdrawing_the_old_reader() {
    use super::live_frames::{install, offered};
    use worth_query_decl::PurposeId;
    use worth_query_host::DisplayFrame;
    let (_home, session) = editor_home();
    let mut display = session.live_display().unwrap();
    install(&mut display);
    let prior = *display.shown().unwrap().head();
    let session = session.with_purpose(Some(PurposeId::new(17)));
    assert!(matches!(display.poll().unwrap(), DisplayFrame::Withdrawn));
    let next = offered(&mut display);
    assert_ne!(*next.shown().head(), prior);
    assert_eq!(next.shown().pin().purpose(), session.purpose());
}
