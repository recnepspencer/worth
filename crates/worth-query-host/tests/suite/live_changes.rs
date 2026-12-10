//! Live change streams classify each changed row for their principal, and
//! disclosure fingerprints separate audiences exactly when their views
//! differ.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use worth_query_host::{Acted, ChangeDelivery, ChangeKind, ReadAccess, Run};

use super::fixture::{editor_home, entrant, part, principal, Edit, Part, VIEWER};

#[test]
fn change_stream_reports_inserts_updates_and_removals() {
    let (_home, editor) = editor_home();
    let mut stream = editor.subscribe_changes().unwrap();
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
    let ChangeDelivery::Changes(inserted) = stream.poll().unwrap() else {
        panic!("lagged")
    };
    assert_eq!(inserted.len(), 1);
    assert_eq!(
        (inserted[0].entity, inserted[0].row, inserted[0].kind),
        (a.id(), "cad.part", ChangeKind::Inserted)
    );
    editor
        .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| {
            w.add(a, Part::REVISIONS, 1)
        })
        .and_then(Acted::executed)
        .unwrap();
    let ChangeDelivery::Changes(updated) = stream.poll().unwrap() else {
        panic!("lagged")
    };
    assert_eq!(updated[0].kind, ChangeKind::Updated { aspect_mask: 0b10 });
    editor
        .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| w.delete(a))
        .and_then(Acted::executed)
        .unwrap();
    let ChangeDelivery::Changes(removed) = stream.poll().unwrap() else {
        panic!("lagged")
    };
    assert_eq!(removed[0].kind, ChangeKind::Removed);
    assert_eq!(stream.poll().unwrap(), ChangeDelivery::Changes(Vec::new()));
}

#[test]
fn change_stream_of_an_ungranted_principal_sees_no_rows() {
    let (home, editor) = editor_home();
    let stranger = home.session(entrant(&home, "stranger")).unwrap();
    let mut stream = stranger.subscribe_changes().unwrap();
    editor
        .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| {
            w.insert(part("a", 1, 1))
        })
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(stream.poll().unwrap(), ChangeDelivery::Changes(Vec::new()));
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
    let mut stream = editor.subscribe_changes().unwrap();
    editor
        .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| {
            w.insert(part("bolt", 1, 1))
        })
        .and_then(Acted::executed)
        .unwrap();
    assert!(
        matches!(stream.poll().unwrap(), ChangeDelivery::Lagged { missed: 1 }),
        "one row already overflows a one-byte window"
    );
    editor
        .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| {
            w.insert(part("nut", 2, 2))
        })
        .and_then(Acted::executed)
        .unwrap();
    assert!(matches!(
        stream.poll().unwrap(),
        ChangeDelivery::Lagged { .. }
    ));
}
