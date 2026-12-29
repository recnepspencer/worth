//! Every live handle (a change stream, a live page, a live fold)
//! follows its principal's authority through one cursor: a denial that
//! writes no row of the branch wakes it and resynchronizes it, and a grant
//! window lapsing with no commit at all is announced ahead by
//! `next_posture_boundary` and found by the first poll at or after it.
//! None of them serves a row decided under the authority that lapsed. A
//! posture the principal moves to through nothing it observes is never
//! told, even when the poll adopting it fails.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use worth_query_host::{
    Ability, Acted, BranchId, EntityId, Error, Frame, Grant, GrantTarget, Home, ManualClock, Pace,
    RamDisk, RamMedia, Rights, Run, Session, Timestamp,
};

use super::fixture::{
    clock, config_at, editor_home, entrant, grant, open_on, part, principal, rights_on, text, Cad,
    Doc, Docs, DriveEdit, Edit, FiledIn, Folder, Held, Part, PartsByName, RefusedReads, Seen,
    EDITOR, SCOPE, VIEWER,
};
use super::live_revocation::{tells_nothing_hidden, told_beside};
use super::posture_isolation::{drive_on, refile};

/// An editor with one part and a reader of the shared scope, on a manual
/// clock, with the reader’s grant opening or lapsing at the boundary.
fn window(boundary: Timestamp, opening: bool) -> (Arc<ManualClock>, Home<Cad>, Session<Cad>) {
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
    let grant = Grant::allow(id, reader, rights, GrantTarget::Scope(SCOPE));
    let grant = if opening {
        grant.starting_at(boundary)
    } else {
        grant.expiring_at(boundary)
    };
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
    let mut stream = reader.changes().unwrap();
    let (wakes, wake) = counter();
    stream.on_dirty(wake).unwrap();
    let governance = home.governance();
    let id = governance.grant_id(b"reader denied");
    let rights = Rights::of(VIEWER);
    let denial = Grant::deny(id, reader.principal(), rights, GrantTarget::Scope(SCOPE));
    governance.grant(&denial).unwrap();
    assert_eq!(wakes.load(Ordering::SeqCst), 1, "woken by the denial");
    assert!(matches!(stream.poll().unwrap(), Frame::Reset(_)));
    assert_eq!(stream.poll().unwrap(), Frame::Quiet);
}

#[test]
fn a_lapse_with_no_commit_reaches_every_live_handle_at_its_boundary() {
    let lapses = Timestamp::from_unix_micros(2_000_000);
    let (clock, _home, reader) = window(lapses, false);
    let mut stream = reader.changes().unwrap();
    let mut page = Held::new(reader.live(PartsByName, Pace::immediate()).unwrap());
    let live = reader.live(PartsByName, Pace::immediate()).unwrap();
    let mut total = live.fold(Part::X);
    assert_eq!(page.poll(), Seen::Rows(1));
    total.poll().unwrap();
    assert_eq!(total.folded().unwrap().count, 1);
    for boundary in [
        stream.next_posture_boundary().unwrap(),
        page.next_posture_boundary().unwrap(),
        total.next_posture_boundary().unwrap(),
    ] {
        assert_eq!(boundary, Some(lapses));
    }
    clock.advance(Duration::from_secs(1)).unwrap();
    assert!(matches!(stream.poll().unwrap(), Frame::Reset(_)));
    assert_eq!(page.poll(), Seen::Rows(0));
    total.poll().unwrap();
    assert_eq!(
        total.folded().unwrap().count,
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
            &[Ability::Delete],
            GrantTarget::Branch(branch),
        );
        let session = home.session(reader).unwrap();
        session.branches().switch(branch).unwrap();
        let stream = session.changes().unwrap();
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

/// Everything the reader of a drive is told, one wall reading of some polls
/// refused, while a doc it may not see is `refiled` between folders it may
/// not see, or left where it is.
fn told_beside_a_hidden_doc(refiled: bool, nth: u64) -> (Vec<String>, bool) {
    let clock = RefusedReads::new();
    let (_home, editor, reader, (_, second, shown)) = drive_on(config_at(clock.clone()));
    let (third, hidden) = editor
        .act::<DriveEdit, _>(Run::Fresh, editor.principal(), None, |w| {
            let label = text("third");
            let (third, doc) = (w.insert(Folder { label })?, w.insert(Doc { size: 9 })?);
            w.relate::<FiledIn>(doc, second)?;
            Ok((third, doc))
        })
        .and_then(Acted::executed)
        .unwrap()
        .0;
    let posture = || reader.pin().unwrap().disclosure_fingerprint().unwrap();
    let mut filed = (second, third);
    told_beside(
        (&clock, nth),
        &reader,
        Docs,
        || {
            editor
                .act::<DriveEdit, _>(Run::Fresh, editor.principal(), None, |w| {
                    w.set(shown, Doc::SIZE, 8)
                })
                .and_then(Acted::executed)
                .unwrap();
        },
        || {
            if refiled {
                let before = posture();
                refile(&editor, hidden, filed);
                filed = (filed.1, filed.0);
                assert_ne!(posture(), before, "the refiling moved the posture");
            }
        },
    )
}

#[test]
fn a_posture_readopted_unseen_beside_a_poll_refused_at_any_step_is_told_as_none() {
    tells_nothing_hidden(told_beside_a_hidden_doc);
}

#[test]
fn display_expires_answers_then_withdraws_at_the_rights_boundary() {
    use super::fixture::PartCount;
    use super::live_frames::offered;
    use worth_query_host::{Accepted, DisplayFrame, Reading};
    let end = Timestamp::from_unix_micros(2_000_000);
    let due = Timestamp::from_unix_micros(1_500_000);
    let (clock, _home, s) = window(end, false);
    let mut d = s.live_display().unwrap();
    let first = offered(&mut d);
    let key = first.shown().view().clone();
    let token = *first.shown().head();
    let expires = first
        .shown()
        .pin()
        .produce::<PartCount>(Reading::self_contained_untracked(b"until"), |_| {
            Ok(1_500_000)
        })
        .unwrap();
    assert_eq!(due, Timestamp::from_unix_micros(expires as i64));
    assert_eq!(d.accept(first, Some(due)).unwrap(), Accepted::Shown);
    assert_eq!(d.next_wake().unwrap(), Some(due));
    assert!(matches!(d.poll().unwrap(), DisplayFrame::Quiet));
    clock.advance(Duration::from_millis(500)).unwrap();
    let refreshed = offered(&mut d);
    assert_eq!(*refreshed.shown().head(), token);
    assert_eq!(refreshed.shown().as_of(), due);
    assert_ne!(refreshed.shown().view(), &key);
    assert_eq!(
        d.accept(refreshed, Some(due)).unwrap(),
        Accepted::Superseded
    );
    let refreshed = offered(&mut d);
    assert_eq!(d.accept(refreshed, None).unwrap(), Accepted::Shown);
    assert_eq!(d.next_wake().unwrap(), Some(end));
    clock.advance(Duration::from_millis(500)).unwrap();
    assert!(matches!(d.poll().unwrap(), DisplayFrame::Withdrawn));
    assert!(d.shown().is_none());
    assert!(offered(&mut d)
        .shown()
        .pin()
        .query_all(PartsByName)
        .unwrap()
        .is_empty());
}

#[test]
fn losing_and_regaining_inherited_read_both_withdraw_the_display() {
    use super::live_frames::install;
    use worth_query_host::DisplayFrame;
    let (_home, editor, reader, (first, second, doc)) = super::posture_isolation::drive();
    let mut d = reader.live_display().unwrap();
    install(&mut d);
    for (from, to, visible) in [(first, second, false), (second, first, true)] {
        refile(&editor, doc, (from, to));
        assert!(matches!(d.poll().unwrap(), DisplayFrame::Withdrawn));
        assert!(d.shown().is_none());
        install(&mut d);
        assert_eq!(d.shown().unwrap().pin().exists(doc).unwrap(), visible);
    }
}

#[test]
fn display_withdraws_when_access_opens_without_a_commit() {
    use super::live_frames::{install, offered};
    use worth_query_host::DisplayFrame;
    let start = Timestamp::from_unix_micros(2_000_000);
    let (clock, _home, reader) = window(start, true);
    let mut d = reader.live_display().unwrap();
    install(&mut d);
    assert!(d
        .shown()
        .unwrap()
        .pin()
        .query_all(PartsByName)
        .unwrap()
        .is_empty());
    assert_eq!(d.next_wake().unwrap(), Some(start));
    clock.advance(Duration::from_secs(1)).unwrap();
    assert!(matches!(d.poll().unwrap(), DisplayFrame::Withdrawn));
    assert!(d.shown().is_none());
    assert_eq!(
        offered(&mut d)
            .shown()
            .pin()
            .query_all(PartsByName)
            .unwrap()
            .len(),
        1
    );
}
