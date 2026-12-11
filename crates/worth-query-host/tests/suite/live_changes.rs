//! Live change streams classify each changed row for their principal, and
//! disclosure fingerprints separate audiences exactly when their views
//! differ.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use worth_query_host::{Acted, ChangeKind, Frame, Pace, Run};

use super::fixture::{
    editor_home, entrant, part, principal, Edit, Held, Part, PartsAtX, Seen, VIEWER,
};

#[test]
fn change_stream_reports_inserts_updates_and_removals() {
    let (_home, editor) = editor_home();
    let mut stream = editor.changes().unwrap();
    let woken = Arc::new(AtomicUsize::new(0));
    let counter = woken.clone();
    stream
        .on_dirty(move || {
            counter.fetch_add(1, Ordering::SeqCst);
        })
        .unwrap();
    let (a, _) = editor
        .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| {
            w.insert(part("a", 1, 1))
        })
        .and_then(Acted::executed)
        .unwrap();
    assert!(woken.load(Ordering::SeqCst) >= 1);
    let Frame::Delta(inserted) = stream.poll().unwrap() else {
        panic!("no delta")
    };
    assert_eq!(inserted.len(), 1);
    assert_eq!(
        (
            inserted[0].entity,
            inserted[0].row,
            inserted[0].kind.clone()
        ),
        (a.id(), "cad.part", ChangeKind::Inserted)
    );
    editor
        .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| {
            w.add(a, Part::REVISIONS, 1)
        })
        .and_then(Acted::executed)
        .unwrap();
    let Frame::Delta(updated) = stream.poll().unwrap() else {
        panic!("no delta")
    };
    assert_eq!(
        updated[0].kind,
        ChangeKind::Updated {
            fields: vec![Part::REVISIONS.id()]
        }
    );
    editor
        .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| w.delete(a))
        .and_then(Acted::executed)
        .unwrap();
    let Frame::Delta(removed) = stream.poll().unwrap() else {
        panic!("no delta")
    };
    assert_eq!(removed[0].kind, ChangeKind::Removed);
    assert_eq!(stream.poll().unwrap(), Frame::Quiet);
}

#[test]
fn change_stream_of_an_ungranted_principal_sees_no_rows() {
    let (home, editor) = editor_home();
    let stranger = home.session(entrant(&home, "stranger")).unwrap();
    let mut stream = stranger.changes().unwrap();
    editor
        .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| {
            w.insert(part("a", 1, 1))
        })
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(stream.poll().unwrap(), Frame::Quiet);
}

#[test]
fn disclosure_fingerprint_is_stable_for_one_view_and_moves_with_its_grants() {
    let (home, editor) = editor_home();
    editor
        .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| {
            w.insert(part("a", 1, 1))
        })
        .and_then(Acted::executed)
        .unwrap();
    let viewer = home.session(principal(&home, "viewer", VIEWER)).unwrap();
    let pinned = viewer.pin().unwrap();
    let before = pinned.disclosure_fingerprint().unwrap();
    assert_eq!(
        before,
        viewer.pin().unwrap().disclosure_fingerprint().unwrap()
    );
    assert_ne!(
        before,
        editor.pin().unwrap().disclosure_fingerprint().unwrap()
    );
    home.governance()
        .revoke(
            worth_query_host::GrantTarget::Scope(super::fixture::SCOPE),
            home.governance().grant_id(b"viewer"),
        )
        .unwrap();
    assert_ne!(
        before,
        viewer.pin().unwrap().disclosure_fingerprint().unwrap()
    );
    assert_ne!(
        before,
        pinned.disclosure_fingerprint().unwrap(),
        "a revocation reaches a snapshot pinned before it"
    );
}

#[test]
fn a_stream_whose_changes_overflow_its_byte_window_reports_lag() {
    let home = super::fixture::open_on(
        worth_query_host::RamMedia::new(&worth_query_host::RamDisk::new()),
        super::fixture::config().change_window_bytes(1),
    );
    let editor = home
        .session(principal(&home, "editor", super::fixture::EDITOR))
        .unwrap();
    let mut stream = editor.changes().unwrap();
    editor
        .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| {
            w.insert(part("bolt", 1, 1))
        })
        .and_then(Acted::executed)
        .unwrap();
    assert!(
        stream.poll().unwrap() == Frame::Reset(1),
        "one row already overflows a one-byte window"
    );
    editor
        .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| {
            w.insert(part("nut", 2, 2))
        })
        .and_then(Acted::executed)
        .unwrap();
    assert!(matches!(stream.poll().unwrap(), Frame::Reset(_)));
}

#[test]
fn a_stream_resuming_from_lag_wakes_on_the_very_next_commit() {
    let home = super::fixture::open_on(
        worth_query_host::RamMedia::new(&worth_query_host::RamDisk::new()),
        super::fixture::config().live_capacity(std::num::NonZeroUsize::MIN),
    );
    let editor = home
        .session(principal(&home, "editor", super::fixture::EDITOR))
        .unwrap();
    let mut page = Held::new(editor.live(PartsAtX { x: 1 }, Pace::immediate()).unwrap());
    page.on_dirty(|| {}).unwrap();
    assert_eq!(page.poll(), Seen::Rows(0));
    let mut stream = editor.changes().unwrap();
    let wakes = Arc::new(AtomicUsize::new(0));
    let count = wakes.clone();
    stream
        .on_dirty(move || {
            count.fetch_add(1, Ordering::SeqCst);
        })
        .unwrap();
    let insert = |name: &str| {
        editor
            .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| {
                w.insert(part(name, 1, 1))
            })
            .and_then(Acted::executed)
            .unwrap()
            .0
    };
    let next = insert("bolt");
    insert("nut");
    assert_eq!(wakes.swap(0, Ordering::SeqCst), 1);
    assert_eq!(stream.poll().unwrap(), Frame::Reset(1));
    assert_eq!(page.poll(), Seen::Rows(2));
    assert_eq!(
        (page.stats().wakes_delivered, page.stats().evaluations),
        (1, 2)
    );
    editor
        .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| {
            w.set(next, Part::Y, 9)
        })
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(wakes.load(Ordering::SeqCst), 1);
    assert_eq!(page.stats().wakes_delivered, 2);
    assert_eq!(page.poll(), Seen::Rows(2));
    assert_eq!(page.stats().evaluations, 3);
    assert_eq!(page.rows()[1].entity(), next.id());
    assert!(matches!(stream.poll().unwrap(), Frame::Delta(rows)
        if rows.len() == 1 && rows[0].entity == next.id()));
    assert_eq!(stream.poll().unwrap(), Frame::Quiet);
}

#[test]
fn the_change_window_counts_the_field_ids_of_an_update() {
    use std::mem::size_of;
    use worth_query_decl::FieldId;
    use worth_query_host::{RamDisk, RamMedia, RowChange};
    let poll = |bytes: usize, two: bool| {
        let config = super::fixture::config().change_window_bytes(u64::try_from(bytes).unwrap());
        let home = super::fixture::open_on(RamMedia::new(&RamDisk::new()), config);
        let editor = home
            .session(principal(&home, "editor", super::fixture::EDITOR))
            .unwrap();
        let (row, _) = editor
            .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| {
                w.insert(part("a", 1, 1))
            })
            .and_then(Acted::executed)
            .unwrap();
        let mut stream = editor.changes().unwrap();
        editor
            .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| {
                if two {
                    w.set(row, Part::Y, 3)?;
                }
                w.set(row, Part::X, 2)
            })
            .and_then(Acted::executed)
            .unwrap();
        stream.poll().unwrap()
    };
    for fields in [vec![Part::X.id()], vec![Part::X.id(), Part::Y.id()]] {
        let bytes = size_of::<RowChange>() + fields.len() * size_of::<FieldId>();
        let two = fields.len() == 2;
        assert_eq!(poll(bytes - 1, two), Frame::Reset(1));
        let Frame::Delta(changes) = poll(bytes, two) else {
            panic!("the update fits exactly")
        };
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].kind, ChangeKind::Updated { fields });
    }
}
