//! A principal's disclosure posture folds only the authority that can
//! decide what it sees: another principal's registration, grant, grant
//! window or revocation leaves it byte-identical (and its debounced watch
//! quiet), while its own grants, its groups' grants and the grant its own
//! is delegated from move it. Under a policy that inherits through
//! relations, moving a row between folders re-decides the memo, the live
//! aggregate, a watch and a snapshot pinned before the move at once, while
//! a commit that moves no edge re-decides none of them.

use std::time::Duration;

use worth_query_decl::{
    worth_program, BoundedString, BranchAuthorization, EntityRef, RebacPolicy, WorthProducer,
    WorthQuery, WorthRelation, WorthSchema,
};
use worth_query_host::{
    Ability, DisclosureFingerprint, Grant, GrantTarget, Home, PinnedSnapshot, ReadAccess, Reading,
    Rights, Session, Timestamp, WatchDelivery, WatchPolicy, MAIN,
};

use super::fixture::{
    clock, config, grant, observed, open_on, principal, rights_on, text, Cad, Memo, PartsByName,
    EDITOR, SCOPE, VIEWER,
};

fn fingerprint<P>(session: &Session<P>) -> DisclosureFingerprint {
    session.pin().unwrap().disclosure_fingerprint().unwrap()
}

#[test]
fn another_principals_authority_never_moves_a_posture_or_wakes_its_watch() {
    let clock = clock();
    let home = open_on(
        worth_query_host::RamMedia::new(&worth_query_host::RamDisk::new()),
        config_on(&clock),
    );
    let alice = home.session(principal(&home, "alice", VIEWER)).unwrap();
    let mut watch = alice
        .watch_query(PartsByName, WatchPolicy::debounce(span(1_000_000)))
        .unwrap();
    assert!(matches!(watch.poll().unwrap(), WatchDelivery::Changed(_)));
    let before = fingerprint(&alice);
    let governance = home.governance();
    let bob = governance.register_principal(b"bob").unwrap();
    let lapses = Timestamp::from_unix_micros(3_000_000);
    let id = governance.grant_id(b"bob reads");
    let bobs = Grant::allow(id, bob, Rights::of(VIEWER), GrantTarget::Scope(SCOPE));
    governance.grant(&bobs.expiring_at(lapses)).unwrap();
    governance.add_member(bob, group(&home)).unwrap();
    assert_eq!(fingerprint(&alice), before, "bob's grant is not alice's");
    clock.advance(Duration::from_secs(5)).unwrap();
    assert_eq!(fingerprint(&alice), before, "nor is its window lapsing");
    governance.revoke(GrantTarget::Scope(SCOPE), id).unwrap();
    governance.deactivate_principal(bob).unwrap();
    assert_eq!(fingerprint(&alice), before, "nor its revocation");
    assert!(
        matches!(watch.poll().unwrap(), WatchDelivery::Quiet),
        "alice's watch never woke for bob's authority"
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
    let governance = home.governance();
    let carol = home.session(principal(&home, "carol", VIEWER)).unwrap();
    let dave = home.session(principal(&home, "dave", VIEWER)).unwrap();
    let group = group(&home);
    governance.add_member(carol.principal(), group).unwrap();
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
    let parent = governance.grant_id(b"group delegates");
    let delegating = Grant::allow(parent, group, Rights::of(VIEWER), GrantTarget::Scope(SCOPE));
    governance.grant(&delegating.delegable()).unwrap();
    let child = governance.grant_id(b"dave delegated");
    let delegated = Grant::allow(
        child,
        dave.principal(),
        Rights::of(VIEWER),
        GrantTarget::Scope(SCOPE),
    );
    governance.grant(&delegated.delegated_from(parent)).unwrap();
    let dave_delegated = fingerprint(&dave);
    governance
        .revoke(GrantTarget::Scope(SCOPE), parent)
        .unwrap();
    assert_ne!(
        fingerprint(&dave),
        dave_delegated,
        "the delegating grant decided dave's"
    );
}

fn group(home: &Home<Cad>) -> worth_query_host::EntityId {
    home.governance().register_principal(b"group").unwrap()
}

fn span(micros: u64) -> worth_query_host::TickSpan {
    worth_query_host::TickSpan::new(micros).unwrap()
}

fn config_on(
    clock: &std::sync::Arc<worth_query_host::ManualClock>,
) -> worth_query_host::HomeConfig {
    worth_query_host::HomeConfig::new(super::fixture::HOME, clock.clone()).cursor_key([7; 32])
}

#[derive(WorthSchema)]
#[worth(entity = "drive.folder")]
pub struct Folder {
    pub label: BoundedString<16>,
}

#[derive(WorthSchema)]
#[worth(entity = "drive.doc")]
pub struct Doc {
    pub size: i64,
}

/// A doc filed in a folder: a grant on the folder covers what it files.
#[derive(WorthSchema)]
#[worth(relation = "drive.filed_in", from = Doc, to = Folder)]
pub struct FiledIn;

/// A doc's size as its reader sees it.
#[derive(WorthProducer)]
#[worth(producer = "drive.seen_size", evaluation = fresh, output = i64, reads(Doc))]
pub struct SeenSize;

/// Every doc its reader may see.
#[derive(WorthQuery)]
#[worth(query = "drive.docs", from = Doc, public, order_by(size))]
pub struct Docs;

worth_program! {
    pub struct Drive;
    name: "drive.core",
    version: 1,
    entities: [Folder, Doc],
    relations: [FiledIn],
    queries: [Docs],
    producers: [SeenSize],
    authorization: BranchAuthorization::all_from(
        RebacPolicy::new().inherit_through(FiledIn::RELATION.kind())
    ),
}

type Filed = (EntityRef<Folder>, EntityRef<Folder>, EntityRef<Doc>);

/// An editor's drive with two folders and one doc filed in the first, and
/// a reader granted the first folder alone.
pub(super) fn drive() -> (Home<Drive>, Session<Drive>, Session<Drive>, Filed) {
    drive_home()
}

/// The drive, with its home.
fn drive_home() -> (Home<Drive>, Session<Drive>, Session<Drive>, Filed) {
    let media = worth_query_host::RamMedia::new(&worth_query_host::RamDisk::new());
    let home = Home::<Drive>::open(media, config()).unwrap().0;
    let governance = home.governance();
    let editor = governance.register_principal(b"editor").unwrap();
    let reader = governance.register_principal(b"reader").unwrap();
    for (label, who, rights, target) in [
        ("editor rows", editor, EDITOR, GrantTarget::Scope(SCOPE)),
        ("editor main", editor, EDITOR, GrantTarget::Branch(MAIN)),
    ] {
        let id = governance.grant_id(label.as_bytes());
        governance
            .grant(&Grant::allow(id, who, rights_on(target, rights), target))
            .unwrap();
    }
    let editor = home.session(editor).unwrap();
    let filed = (editor.batch().unwrap())
        .run(|w| {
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
        .unwrap()
        .0;
    let id = governance.grant_id(b"reader first");
    let rights = Rights::of(&[Ability::Read]);
    let target = GrantTarget::Entity(filed.0.id());
    governance
        .grant(&Grant::allow(id, reader, rights, target))
        .unwrap();
    let enter = Rights::of(&[Ability::Enter]);
    let id = governance.grant_id(b"reader enters main");
    governance
        .grant(&Grant::allow(id, reader, enter, GrantTarget::Branch(MAIN)))
        .unwrap();
    let reader = home.session(reader).unwrap();
    (home, editor, reader, filed)
}

pub(super) fn refile(
    editor: &Session<Drive>,
    doc: EntityRef<Doc>,
    (from, to): (EntityRef<Folder>, EntityRef<Folder>),
) {
    (editor.batch().unwrap())
        .run(|w| {
            w.unrelate::<FiledIn>(doc, from)?;
            w.relate::<FiledIn>(doc, to)
        })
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
    let rows = [doc.id()];
    let reading = Reading::of(b"seen").rows(&rows);
    observed(home, || {
        pinned
            .memoized::<SeenSize>(reading, |reads| {
                Ok(reads.get(doc).map_or(-1, |doc| doc.size))
            })
            .unwrap()
    })
}

#[test]
fn moving_a_row_out_of_a_granted_folder_re_decides_the_memo_and_the_aggregate() {
    let (home, editor, reader, (first, second, doc)) = drive();
    let mut total = reader.aggregate::<Doc>(Doc::SIZE).unwrap();
    assert_eq!((total.value().count, total.value().sum), (1, 7));
    assert_eq!(seen(&home, &reader, doc), (7, Memo::Produced));
    assert_eq!(seen(&home, &reader, doc), (7, Memo::Reused));
    refile(&editor, doc, (first, second));
    assert_eq!(
        seen(&home, &reader, doc),
        (-1, Memo::Produced),
        "the doc left the reader's folder: the memo never answers from before"
    );
    let after = total.refresh().unwrap();
    assert_eq!((after.count, after.sum), (0, 0), "nor does the aggregate");
    refile(&editor, doc, (second, first));
    assert_eq!(
        total.refresh().unwrap().count,
        1,
        "filing it back discloses it again"
    );
    assert_eq!(seen(&home, &reader, doc).0, 7);
}

#[test]
fn moving_a_row_out_of_a_granted_folder_wakes_the_watch_at_once() {
    let (_, editor, reader, (first, second, doc)) = drive();
    let mut watch = reader
        .watch_query(Docs, WatchPolicy::debounce(span(60_000_000)))
        .unwrap();
    let rows = |delivery| match delivery {
        WatchDelivery::Changed(page) => Some(page.rows().len()),
        WatchDelivery::Pending { .. } | WatchDelivery::Quiet => None,
    };
    assert_eq!(rows(watch.poll().unwrap()), Some(1));
    refile(&editor, doc, (first, second));
    assert_eq!(
        rows(watch.poll().unwrap()),
        Some(0),
        "the edge decided what the reader saw: the watch answers without waiting"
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
fn an_ordinary_data_commit_keeps_the_posture_the_memo_and_a_debounced_watch() {
    let (home, editor, reader, (first, _, doc)) = drive();
    let before = reader.pin().unwrap().disclosure_fingerprint().unwrap();
    let mut watch = reader
        .watch_query(Docs, WatchPolicy::debounce(span(60_000_000)))
        .unwrap();
    assert!(matches!(watch.poll().unwrap(), WatchDelivery::Changed(_)));
    assert_eq!(seen(&home, &reader, doc), (7, Memo::Produced));
    (editor.batch().unwrap())
        .run(|w| {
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
        matches!(watch.poll().unwrap(), WatchDelivery::Pending { .. }),
        "the change waits out the debounce instead of re-deciding at once"
    );
}

#[test]
fn the_posture_watch_is_told_of_a_revocation_and_an_edge_move_but_not_of_data() {
    let (home, editor, _reader, (first, second, doc)) = drive_home();
    let governance = home.governance();
    let watch = governance.watch_postures().unwrap();
    (editor.batch().unwrap())
        .run(|w| w.put(doc, Doc { size: 8 }))
        .unwrap();
    assert_eq!(
        watch.poll().unwrap(),
        (Vec::new(), 0),
        "data moves no posture"
    );
    refile(&editor, doc, (first, second));
    let id = governance.grant_id(b"reader first");
    governance
        .revoke(GrantTarget::Entity(first.id()), id)
        .unwrap();
    let (moved, missed) = watch.poll().unwrap();
    let moved: Vec<_> = moved
        .iter()
        .map(|change| (change.authority, change.branches.len()))
        .collect();
    assert_eq!((moved, missed), (vec![(false, 1), (true, 0)], 0));
}
