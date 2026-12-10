//! Every live handle (a change stream, a query watch, a live aggregate)
//! follows its principal's authority through one cursor: a denial that
//! writes no row of the branch wakes it and resynchronizes it, and a grant
//! window lapsing with no commit at all is announced ahead by
//! `next_posture_boundary` and found by the first poll at or after it.
//! None of them serves a row decided under the authority that lapsed.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use worth_query_host::{
    Ability, Acted, BranchId, ChangeDelivery, EntityId, Error, Grant, GrantTarget, Home,
    ManualClock, RamDisk, RamMedia, Rights, Run, Session, Timestamp, WatchDelivery, WatchPolicy,
};

use super::fixture::{
    clock, editor_home, entrant, grant, open_on, part, principal, rights_on, Cad, Edit, Part,
    PartsByName, EDITOR, SCOPE, VIEWER,
};

/// An editor with one part and a reader of the shared scope, on a manual
/// clock; the reader's read lapses at `lapses`.
fn lapsing(lapses: Timestamp) -> (Arc<ManualClock>, Home<Cad>, Session<Cad>) {
    let clock = clock();
    let home = open_on(
        RamMedia::new(&RamDisk::new()),
        super::fixture::config_at(clock.clone()),
    );
    let editor = home.session(principal(&home, "editor", EDITOR)).unwrap();
    editor
        .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| {
            w.insert(part("bolt", 2, 1))
        })
        .and_then(Acted::executed)
        .unwrap();
    let reader = entrant(&home, "reader");
    let governance = home.governance();
    let id = governance.grant_id(b"reader until lapse");
    let rights = rights_on(GrantTarget::Scope(SCOPE), VIEWER);
    let grant = Grant::allow(id, reader, rights, GrantTarget::Scope(SCOPE)).expiring_at(lapses);
    governance.grant(&grant).unwrap();
    let reader = home.session(reader).unwrap();
    (clock, home, reader)
}

fn counter() -> (Arc<AtomicUsize>, impl Fn() + Send + Sync + 'static) {
    let count = Arc::new(AtomicUsize::new(0));
    let seen = count.clone();
    (count, move || {
        seen.fetch_add(1, Ordering::SeqCst);
    })
}

#[test]
fn a_denial_writing_no_row_wakes_a_stream_and_resynchronizes_it() {
    let clock = clock();
    let home = open_on(
        RamMedia::new(&RamDisk::new()),
        super::fixture::config_at(clock),
    );
    let reader = home.session(principal(&home, "reader", VIEWER)).unwrap();
    let mut stream = reader.subscribe_changes().unwrap();
    let (wakes, wake) = counter();
    stream.on_dirty(wake).unwrap();
    let governance = home.governance();
    let id = governance.grant_id(b"reader denied");
    let rights = Rights::of(VIEWER);
    let denial = Grant::deny(id, reader.principal(), rights, GrantTarget::Scope(SCOPE));
    governance.grant(&denial).unwrap();
    assert_eq!(wakes.load(Ordering::SeqCst), 1, "woken by the denial");
    assert!(matches!(
        stream.poll().unwrap(),
        ChangeDelivery::Lagged { .. }
    ));
    assert_eq!(stream.poll().unwrap(), ChangeDelivery::Changes(Vec::new()));
}

#[test]
fn a_lapse_with_no_commit_reaches_every_live_handle_at_its_boundary() {
    let lapses = Timestamp::from_unix_micros(2_000_000);
    let (clock, _home, reader) = lapsing(lapses);
    let mut stream = reader.subscribe_changes().unwrap();
    let mut watch = reader
        .watch_query(PartsByName, WatchPolicy::immediate())
        .unwrap();
    let mut total = reader.aggregate(Part::X).unwrap();
    assert!(
        matches!(watch.poll().unwrap(), WatchDelivery::Changed(page) if page.rows().len() == 1)
    );
    assert_eq!(total.value().count, 1);
    for boundary in [
        stream.next_posture_boundary().unwrap(),
        watch.next_posture_boundary().unwrap(),
        total.next_posture_boundary().unwrap(),
    ] {
        assert_eq!(boundary, Some(lapses));
    }
    clock.advance(Duration::from_secs(1)).unwrap();
    assert!(matches!(
        stream.poll().unwrap(),
        ChangeDelivery::Lagged { .. }
    ));
    assert!(
        matches!(watch.poll().unwrap(), WatchDelivery::Changed(page) if page.rows().is_empty())
    );
    assert_eq!(
        total.refresh().unwrap().count,
        0,
        "the lapsed row leaves at once"
    );
    assert_eq!(stream.next_posture_boundary().unwrap(), None);
}

/// The branch a refusal names, after checking it is the existence-blind
/// `MissingRight { Enter }` for `who`.
fn refused_entry<T: std::fmt::Debug>(result: Result<T, Error>, who: EntityId) -> BranchId {
    let Err(Error::Authz(refused)) = &result else {
        panic!("not an existence-blind refusal: {result:?}");
    };
    let worth_authz::Error::MissingRight {
        principal,
        ability: Ability::Enter,
        target: GrantTarget::Branch(branch),
    } = **refused
    else {
        panic!("not an existence-blind refusal: {refused:?}");
    };
    assert_eq!(principal, who);
    branch
}

#[test]
fn a_live_handle_tells_no_boundary_once_its_branch_is_closed_to_it() {
    let (home, editor) = editor_home();
    let (revoked, deleted) = ("revoked", "deleted");
    let branches = [revoked, deleted].map(|name| editor.branches().create(name).unwrap());
    let reader = entrant(&home, "reader");
    let mut streams = Vec::new();
    for branch in branches {
        grant(
            &home,
            (&format!("reader@{}", branch.get()), reader),
            &[],
            GrantTarget::Branch(branch),
        );
        grant(
            &home,
            (&format!("editor@{}", branch.get()), editor.principal()),
            &[Ability::Merge],
            GrantTarget::Branch(branch),
        );
        let session = home.session(reader).unwrap();
        session.branches().switch(branch).unwrap();
        let stream = session.subscribe_changes().unwrap();
        assert_eq!(stream.next_posture_boundary().unwrap(), None);
        streams.push(stream);
    }
    let governance = home.governance();
    let id = governance.grant_id(format!("reader@{}", branches[0].get()).as_bytes());
    governance
        .revoke(GrantTarget::Branch(branches[0]), id)
        .unwrap();
    editor.branches().delete(deleted).unwrap();
    for (stream, branch) in streams.iter().zip(branches) {
        assert_eq!(
            refused_entry(stream.next_posture_boundary(), reader),
            branch
        );
    }
}
