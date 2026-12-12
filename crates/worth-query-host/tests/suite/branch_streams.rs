//! A change stream opened on a named branch stays on it wherever its
//! session goes, and an access watch wakes only for a move of rights.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use worth_query_host::{
    Ability, Acted, BranchId, EntityId, Frame, Grant, GrantTarget, Home, RamDisk, RamMedia, Rights,
    Run, Session, Timestamp, MAIN,
};

use super::fixture::{
    clock, config_at, editor_home, open_on, part, principal, Cad, Edit, EDITOR, OWNER, VIEWER,
};

fn insert(session: &Session<Cad>, name: &str) -> EntityId {
    session
        .act::<Edit, _>(Run::Fresh, session.principal(), None, |w| {
            w.insert(part(name, 1, 1))
        })
        .and_then(Acted::executed)
        .unwrap()
        .0
        .id()
}

fn counter() -> (Arc<AtomicUsize>, impl Fn() + Send + Sync + 'static) {
    let count = Arc::new(AtomicUsize::new(0));
    let wakes = count.clone();
    (count, move || {
        wakes.fetch_add(1, Ordering::SeqCst);
    })
}

/// A home whose `owner` forked `review` from main, and its session there.
fn forked() -> (Home<Cad>, Session<Cad>, BranchId) {
    let home = super::fixture::ram_home();
    let owner = home.session(principal(&home, "owner", OWNER)).unwrap();
    let review = owner.branches().create("review").unwrap();
    (home, owner, review)
}

#[test]
fn a_stream_on_a_named_branch_never_follows_its_session() {
    let (home, owner, review) = forked();
    let mut pinned = owner.changes_on(MAIN).unwrap();
    let mut following = owner.changes().unwrap();
    let on_main = home.session(owner.principal()).unwrap();
    owner.branches().switch(review).unwrap();
    insert(&owner, "on review");
    assert_eq!(pinned.poll().unwrap(), Frame::Quiet);
    assert!(
        matches!(following.poll().unwrap(), Frame::Delta(rows) if rows.len() == 1),
        "the session's own stream went with it"
    );
    let bolt = insert(&on_main, "on main");
    assert!(
        matches!(pinned.poll().unwrap(), Frame::Delta(rows) if rows[0].entity == bolt),
        "main's commit, though the session stands elsewhere"
    );
}

#[test]
fn an_access_watch_wakes_for_a_revoked_grant_and_for_no_commit() {
    let (home, editor) = editor_home();
    let viewer = home.session(principal(&home, "viewer", VIEWER)).unwrap();
    let (wakes, wake) = counter();
    let watch = viewer.watch_access(MAIN, wake).unwrap();
    insert(&editor, "bolt");
    assert_eq!(wakes.load(Ordering::SeqCst), 0);
    assert_eq!(watch.next_posture_boundary().unwrap(), None);
    let governance = home.governance();
    governance
        .revoke(
            GrantTarget::Branch(MAIN),
            governance.grant_id(b"viewer@main"),
        )
        .unwrap();
    assert_eq!(wakes.load(Ordering::SeqCst), 1);
    assert!(watch.next_posture_boundary().is_err());
    assert!(viewer.watch_access(MAIN, || {}).is_err());
}

#[test]
fn an_access_watch_wakes_when_its_branch_is_deleted() {
    let (_home, owner, review) = forked();
    let (wakes, wake) = counter();
    let _watch = owner.watch_access(review, wake).unwrap();
    owner.branches().delete("review").unwrap();
    assert_eq!(wakes.load(Ordering::SeqCst), 1);
}

#[test]
fn an_access_watch_names_the_instant_its_grant_lapses() {
    let clock = clock();
    let home = open_on(RamMedia::new(&RamDisk::new()), config_at(clock.clone()));
    principal(&home, "editor", EDITOR);
    let governance = home.governance();
    let temp = governance.register_principal(b"temp").unwrap();
    let lapses = Timestamp::from_unix_micros(1_000_500);
    let grant = Grant::allow(
        governance.grant_id(b"temp@main"),
        temp,
        Rights::of(&[Ability::Enter]),
        GrantTarget::Branch(MAIN),
    );
    governance.grant(&grant.expiring_at(lapses)).unwrap();
    let (wakes, wake) = counter();
    let watch = (home.session(temp).unwrap())
        .watch_access(MAIN, wake)
        .unwrap();
    assert_eq!(watch.next_posture_boundary().unwrap(), Some(lapses));
    clock.advance(Duration::from_micros(500)).unwrap();
    assert!(watch.next_posture_boundary().is_err());
    assert_eq!(wakes.load(Ordering::SeqCst), 0, "time wakes nobody");
}
