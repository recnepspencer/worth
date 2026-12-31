//! A principal's disclosure posture folds only the authority that can
//! decide what it sees: another principal's registration, grant, grant
//! window or revocation leaves it byte-identical (and its debounced live
//! query quiet), while its own grants, its groups' grants and the grant its own
//! is delegated from move it. Under a policy that inherits through
//! relations, moving a row between folders re-decides the memo, a live
//! fold, a live page and a snapshot pinned before the move at once, while
//! a commit that moves no edge re-decides none of them.

use crate::suite::one_job::AskOnce;
use std::time::Duration;
use worth_query_ops::PinnedSnapshotOpsExt;

use worth_query_decl::{Ability, EntityRef, Rights, Timestamp};
use worth_query_host::{
    Acted, Grant, GrantTarget, Home, Pace, PinnedSnapshot, Run, Session, SnapshotRead, MAIN,
};
use worth_query_ops::DisclosureFingerprint;

use super::fixture::{
    clock, drive_home, grant, observed, open_on, principal, rights_on, seen_size, sized, text, Cad,
    Doc, Docs, Drive, DriveEdit, FiledIn, Folder, Held, Memo, PartsByName, Seen, SeenSize, EDITOR,
    SCOPE, VIEWER,
};

fn fingerprint<P>(session: &Session<P>) -> DisclosureFingerprint {
    session.pin().unwrap().disclosure_fingerprint().unwrap()
}

#[test]
fn another_principals_authority_never_moves_a_posture_or_wakes_its_live_query() {
    let clock = clock();
    let home = open_on(
        worth_query_open::RamMedia::new(&worth_query_open::RamDisk::new()),
        config_on(&clock),
    );
    let alice = home.session(principal(&home, "alice", VIEWER)).unwrap();
    let mut page = Held::new(
        alice
            .live(PartsByName, Pace::debounce(span(1_000_000)))
            .unwrap(),
    );
    assert!(matches!(page.poll(), Seen::Rows(_)));
    let before = fingerprint(&alice);
    let governance = worth_query_ops::OpsHome::new(&home).governance();
    let bob = home.govern(|tx| tx.set_principal(b"bob", true)).unwrap().0;
    let lapses = Timestamp::from_unix_micros(3_000_000);
    let id = worth_query_host::grant_named(b"bob reads");
    let bobs = Grant::allow(id, bob, Rights::of(VIEWER), GrantTarget::Scope(SCOPE));
    home.govern(|tx| tx.grant(&bobs.expiring_at(lapses)))
        .unwrap();
    home.govern(|tx| tx.set_member(bob, group(&home), true))
        .unwrap();
    assert_eq!(fingerprint(&alice), before, "bob's grant is not alice's");
    clock.advance(Duration::from_secs(5)).unwrap();
    assert_eq!(fingerprint(&alice), before, "nor is its window lapsing");
    home.govern(|tx| tx.revoke(GrantTarget::Scope(SCOPE), id))
        .unwrap();
    governance.deactivate_principal(bob).unwrap();
    assert_eq!(fingerprint(&alice), before, "nor its revocation");
    assert!(
        page.poll() == Seen::Quiet,
        "alice's live query never woke for bob's authority"
    );
    grant(
        &home,
        ("alice more", alice.principal()),
        EDITOR,
        GrantTarget::Scope(SCOPE),
    );
    assert_ne!(fingerprint(&alice), before, "alice's own grant moves it");
}

#[test]
fn a_groups_grant_and_a_delegating_grant_move_the_postures_they_decide() {
    let home = super::fixture::ram_home();
    let carol = home.session(principal(&home, "carol", VIEWER)).unwrap();
    let dave = home.session(principal(&home, "dave", VIEWER)).unwrap();
    let group = group(&home);
    home.govern(|tx| tx.set_member(carol.principal(), group, true))
        .unwrap();
    let (carol_before, dave_before) = (fingerprint(&carol), fingerprint(&dave));
    grant(
        &home,
        ("group reads", group),
        EDITOR,
        GrantTarget::Scope(SCOPE),
    );
    assert_ne!(
        fingerprint(&carol),
        carol_before,
        "carol's group gained a right"
    );
    assert_eq!(fingerprint(&dave), dave_before, "dave is in no group");
    // Dave's grant is delegated from the group's: revoking the group's
    // moves dave too.
    let parent = worth_query_host::grant_named(b"group delegates");
    let delegating = Grant::allow(parent, group, Rights::of(VIEWER), GrantTarget::Scope(SCOPE));
    home.govern(|tx| tx.grant(&delegating.delegable())).unwrap();
    let child = worth_query_host::grant_named(b"dave delegated");
    let delegated = Grant::allow(
        child,
        dave.principal(),
        Rights::of(VIEWER),
        GrantTarget::Scope(SCOPE),
    );
    home.govern(|tx| tx.grant(&delegated.delegated_from(parent)))
        .unwrap();
    let dave_delegated = fingerprint(&dave);
    home.govern(|tx| tx.revoke(GrantTarget::Scope(SCOPE), parent))
        .unwrap();
    assert_ne!(
        fingerprint(&dave),
        dave_delegated,
        "the delegating grant decided dave's"
    );
}

fn group(home: &Home<Cad>) -> worth_query_decl::EntityId {
    home.govern(|tx| tx.set_principal(b"group", true))
        .unwrap()
        .0
}

pub(super) fn span(micros: u64) -> worth_query_host::TickSpan {
    worth_query_host::TickSpan::new(micros).unwrap()
}

fn config_on(
    clock: &std::sync::Arc<worth_query_open::ManualClock>,
) -> worth_query_open::HomeConfig {
    super::fixture::config_at(clock.clone())
}

type Filed = (EntityRef<Folder>, EntityRef<Folder>, EntityRef<Doc>);

/// An editor's drive with two folders and one doc filed in the first, and
/// a reader granted the first folder alone.
pub(super) fn drive() -> (Home<Drive>, Session<Drive>, Session<Drive>, Filed) {
    drive_in(drive_home(seen_size))
}

/// The drive, under `config`.
pub(super) fn drive_on(
    config: worth_query_open::HomeConfig,
) -> (Home<Drive>, Session<Drive>, Session<Drive>, Filed) {
    let media = worth_query_open::RamMedia::new(&worth_query_open::RamDisk::new());
    let home = sized(worth_query_open::HomeBuilder::<Drive>::new(media, config));
    drive_in(home.open().unwrap().0)
}

/// The drive in `home`, which is empty.
pub(super) fn drive_in(home: Home<Drive>) -> (Home<Drive>, Session<Drive>, Session<Drive>, Filed) {
    let editor = home
        .govern(|tx| tx.set_principal(b"editor", true))
        .unwrap()
        .0;
    let reader = home
        .govern(|tx| tx.set_principal(b"reader", true))
        .unwrap()
        .0;
    for (label, who, rights, target) in [
        ("editor rows", editor, EDITOR, GrantTarget::Scope(SCOPE)),
        ("editor main", editor, EDITOR, GrantTarget::Branch(MAIN)),
    ] {
        let id = worth_query_host::grant_named(label.as_bytes());
        home.govern(|tx| tx.grant(&Grant::allow(id, who, rights_on(target, rights), target)))
            .unwrap();
    }
    let editor = home.session(editor).unwrap();
    let filed = editor
        .act(Run::fresh(editor.principal(), DriveEdit {}), |w, _| {
            let first = w.insert(Folder {
                label: text("first"),
            })?;
            let second = w.insert(Folder {
                label: text("second"),
            })?;
            let doc = w.insert(Doc { size: 7 })?;
            w.relate::<FiledIn>(doc, first)?;
            Ok((first, second, doc))
        })
        .and_then(Acted::executed)
        .unwrap()
        .0;
    let id = worth_query_host::grant_named(b"reader first");
    let rights = Rights::of(&[Ability::Read]);
    let target = GrantTarget::Entity(filed.0.id());
    home.govern(|tx| tx.grant(&Grant::allow(id, reader, rights, target)))
        .unwrap();
    let enter = Rights::of(&[Ability::Enter]);
    let id = worth_query_host::grant_named(b"reader enters main");
    home.govern(|tx| tx.grant(&Grant::allow(id, reader, enter, GrantTarget::Branch(MAIN))))
        .unwrap();
    let reader = home.session(reader).unwrap();
    (home, editor, reader, filed)
}

pub(super) fn refile(
    editor: &Session<Drive>,
    doc: EntityRef<Doc>,
    (from, to): (EntityRef<Folder>, EntityRef<Folder>),
) {
    editor
        .act(Run::fresh(editor.principal(), DriveEdit {}), |w, _| {
            w.unrelate::<FiledIn>(doc, from)?;
            w.relate::<FiledIn>(doc, to)
        })
        .and_then(Acted::executed)
        .unwrap();
}

/// The doc's size as `reader`'s memo answers it, and whether it reran.
pub(super) fn seen(
    home: &Home<Drive>,
    reader: &Session<Drive>,
    doc: EntityRef<Doc>,
) -> (i64, Memo) {
    seen_through(home, &reader.pin().unwrap(), doc)
}

/// The doc's size as the memo answers it through `pinned`.
pub(super) fn seen_through(
    home: &Home<Drive>,
    pinned: &PinnedSnapshot<Drive>,
    doc: EntityRef<Doc>,
) -> (i64, Memo) {
    observed(home, || pinned.once::<SeenSize>(doc).unwrap())
}

#[test]
fn moving_a_row_out_of_a_granted_folder_re_decides_the_memo_and_the_fold() {
    let (home, editor, reader, (first, second, doc)) = drive();
    let mut total = reader
        .live(Docs, Pace::immediate())
        .unwrap()
        .with_fold(Doc::SIZE);
    total.poll().unwrap();
    let value = total.folded().unwrap();
    assert_eq!((value.count, value.sum), (1, 7));
    assert_eq!(seen(&home, &reader, doc), (7, Memo::Produced));
    assert_eq!(seen(&home, &reader, doc), (7, Memo::Reused));
    refile(&editor, doc, (first, second));
    assert_eq!(
        seen(&home, &reader, doc),
        (-1, Memo::Produced),
        "the doc left the reader's folder: the memo never answers from before"
    );
    total.poll().unwrap();
    let after = total.folded().unwrap();
    assert_eq!((after.count, after.sum), (0, 0), "nor does the fold");
    refile(&editor, doc, (second, first));
    total.poll().unwrap();
    assert_eq!(
        total.folded().unwrap().count,
        1,
        "filing it back discloses it again"
    );
    assert_eq!(seen(&home, &reader, doc).0, 7);
}

#[test]
fn moving_a_row_out_of_a_granted_folder_wakes_the_live_query_at_once() {
    let (_, editor, reader, (first, second, doc)) = drive();
    let mut page = Held::new(reader.live(Docs, Pace::debounce(span(60_000_000))).unwrap());
    assert_eq!(page.delivered(), Some(1));
    refile(&editor, doc, (first, second));
    assert_eq!(
        page.delivered(),
        Some(0),
        "the edge decided what the reader saw: the page answers without waiting"
    );
}

#[test]
fn a_snapshot_pinned_before_the_move_is_fenced_by_the_edges_now() {
    let (_, editor, reader, (first, second, doc)) = drive();
    let pinned = reader.pin().unwrap();
    assert!(pinned.exists(doc).unwrap());
    let before = pinned.disclosure_fingerprint().unwrap();
    refile(&editor, doc, (first, second));
    assert_ne!(
        pinned.disclosure_fingerprint().unwrap(),
        before,
        "the edges decide what the reader sees: the fingerprint rotates"
    );
    assert!(
        !pinned.exists(doc).unwrap(),
        "the pinned commit is disclosed by the head's edges, which moved"
    );
}

#[test]
fn a_memo_through_a_snapshot_pinned_before_the_move_never_answers_from_before() {
    let (home, editor, reader, (first, second, doc)) = drive();
    let pinned = reader.pin().unwrap();
    assert_eq!(seen_through(&home, &pinned, doc), (7, Memo::Produced));
    assert_eq!(seen_through(&home, &pinned, doc), (7, Memo::Reused));
    refile(&editor, doc, (first, second));
    assert_eq!(
        seen_through(&home, &pinned, doc),
        (-1, Memo::Produced),
        "the head's edges moved: the memo reruns under them"
    );
}

#[test]
fn an_ordinary_data_commit_keeps_the_posture_the_memo_and_a_debounced_live_query() {
    let (home, editor, reader, (first, _, doc)) = drive();
    let before = reader.pin().unwrap().disclosure_fingerprint().unwrap();
    let mut page = Held::new(reader.live(Docs, Pace::debounce(span(60_000_000))).unwrap());
    assert!(matches!(page.poll(), Seen::Rows(_)));
    assert_eq!(seen(&home, &reader, doc), (7, Memo::Produced));
    editor
        .act(Run::fresh(editor.principal(), DriveEdit {}), |w, _| {
            w.insert(Folder {
                label: text("third"),
            })?;
            w.put(
                first,
                Folder {
                    label: text("renamed"),
                },
            )
        })
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(
        reader.pin().unwrap().disclosure_fingerprint().unwrap(),
        before,
        "no edge moved: the posture stands"
    );
    assert_eq!(
        seen(&home, &reader, doc),
        (7, Memo::Reused),
        "nor is the memo re-decided"
    );
    assert!(
        page.poll() == Seen::Pending,
        "the change waits out the debounce instead of re-deciding at once"
    );
}

#[test]
fn the_posture_watch_is_told_of_a_revocation_and_an_edge_move_but_not_of_data() {
    let (home, editor, _reader, (first, second, doc)) = drive();
    let governance = worth_query_ops::OpsHome::new(&home).governance();
    let watch = governance.watch_postures().unwrap();
    editor
        .act(Run::fresh(editor.principal(), DriveEdit {}), |w, _| {
            w.put(doc, Doc { size: 8 })
        })
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(
        watch.poll().unwrap(),
        (Vec::new(), 0),
        "data moves no posture"
    );
    refile(&editor, doc, (first, second));
    let id = worth_query_host::grant_named(b"reader first");
    home.govern(|tx| tx.revoke(GrantTarget::Entity(first.id()), id))
        .unwrap();
    let (moved, missed) = watch.poll().unwrap();
    let moved: Vec<_> = moved
        .iter()
        .map(|change| (change.authority, change.branches.len()))
        .collect();
    assert_eq!((moved, missed), (vec![(false, 1), (true, 0)], 0));
}

#[test]
fn membership_revalidates_a_cached_document_after_it_moves_folders() {
    let (home, editor, reader, (first, second, doc)) = drive();
    let team = home.govern(|tx| tx.set_principal(b"team", true)).unwrap().0;
    home.govern(|tx| {
        tx.grant(&Grant::allow(
            worth_query_host::grant_named(b"team second"),
            team,
            Rights::of(&[Ability::Read]),
            GrantTarget::Entity(second.id()),
        ))
    })
    .unwrap();
    let before = fingerprint(&reader);
    assert_eq!(seen(&home, &reader, doc), (7, Memo::Produced));
    refile(&editor, doc, (first, second));
    let moved = fingerprint(&reader);
    assert_ne!(before, moved);
    assert_eq!(seen(&home, &reader, doc), (-1, Memo::Produced));
    assert_eq!(seen(&home, &reader, doc), (-1, Memo::Reused));
    home.govern(|tx| tx.set_member(reader.principal(), team, true))
        .unwrap();
    assert_ne!(fingerprint(&reader), moved);
    assert_eq!(seen(&home, &reader, doc), (7, Memo::Produced));
    home.govern(|tx| tx.set_member(reader.principal(), team, false))
        .unwrap();
    assert_eq!(seen(&home, &reader, doc).0, -1);
}
