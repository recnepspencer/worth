//! A long field is an ordinary field. An embedder writes and reads it
//! through the typed front door, where it costs a reader only when read,
//! is refused as an ordered key, never outlives what can read it and tells
//! a reader refused it nothing. No embedder can name or forge where the
//! home keeps its bytes.

use worth_query_decl::lowering::Disclosed;
use worth_query_decl::{
    worth_program, BoundedString, BranchAuthorization, EntityRef, InlineBytes, RebacPolicy,
    WorthEntity, WorthIndex, WorthScalar,
};
use worth_query_host::{
    Acted, Draft, Error, Home, HomeId, InstalledAction, Run, Session, SnapshotRead, MAIN,
};
use worth_query_open::{CursorKey, HomeConfig, RamDisk, RamMedia};
use worth_query_ops::{MediaCounterSnapshot, ReclaimLimits};

use super::fixture::{clock, config, principal, OWNER, VIEWER};

/// The least a field holds to be stored outside its row.
const LONG: usize = 16 * 1024;
/// A solid body's shell: 25.8 MB.
const SOLID: usize = 25_800_000;
/// More than any read or write of rows alone moves, and far less than a
/// solid.
const ROWS_ALONE: u64 = 1 << 20;

#[derive(Clone, Debug, PartialEq, WorthEntity)]
#[worth(name = "spill.body")]
pub struct Body {
    pub name: BoundedString<128>,
    pub shell: InlineBytes<{ 32 << 20 }>,
    pub notes: BoundedString<{ 1 << 20 }>,
}

#[derive(WorthEntity)]
#[worth(name = "spill.quote")]
pub struct Quote {
    pub name: BoundedString<128>,
    #[worth(sensitive)]
    pub cost: InlineBytes<{ 32 << 20 }>,
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, WorthScalar)]
#[worth(name = "spill.tag_label", max = 32768)]
pub struct TagLabel(BoundedString<{ 32 << 10 }>);

#[derive(WorthEntity)]
#[worth(name = "spill.tag")]
pub struct Tag {
    pub label: TagLabel,
}

#[derive(WorthIndex)]
#[worth(name = "spill.tags_by_label", on = Tag, ordered(label))]
pub struct ByLabel;

#[worth_query_host::action(name = "spill.insert_body", writes(Body))]
pub fn insert_body(
    draft: &mut Draft<'_, Solids, InsertBody>,
    name: BoundedString<128>,
    shell: InlineBytes<{ 32 << 20 }>,
    notes: BoundedString<{ 1 << 20 }>,
) -> Result<EntityRef<Body>, Error> {
    draft.insert(Body { name, shell, notes })
}

#[worth_query_host::action(name = "spill.set_shell", writes(Body))]
pub fn set_shell(
    draft: &mut Draft<'_, Solids, SetShell>,
    body: EntityRef<Body>,
    shell: InlineBytes<{ 32 << 20 }>,
) -> Result<(), Error> {
    draft.set(body, Body::SHELL, shell)
}

#[worth_query_host::action(name = "spill.insert_body_and_long_tag", writes(Body, Tag))]
pub fn insert_body_and_long_tag(
    draft: &mut Draft<'_, Solids, InsertBodyAndLongTag>,
    shell: InlineBytes<{ 32 << 20 }>,
    notes: BoundedString<{ 1 << 20 }>,
    label: TagLabel,
) -> Result<EntityRef<Tag>, Error> {
    draft.insert(Body {
        name: BoundedString::new("body")?,
        shell,
        notes,
    })?;
    draft.insert(Tag { label })
}

#[worth_query_host::action(name = "spill.insert_tag", writes(Tag))]
pub fn insert_tag(
    draft: &mut Draft<'_, Solids, InsertTag>,
    label: TagLabel,
) -> Result<EntityRef<Tag>, Error> {
    draft.insert(Tag { label })
}

#[worth_query_host::action(name = "spill.insert_quote", writes(Quote))]
pub fn insert_quote(
    draft: &mut Draft<'_, Solids, InsertQuote>,
    name: BoundedString<128>,
    cost: InlineBytes<{ 32 << 20 }>,
) -> Result<EntityRef<Quote>, Error> {
    draft.insert(Quote { name, cost })
}

worth_program! {
    pub struct Solids;
    name: "spill.solids",
    version: 1,


    declare: [
        ByLabel, Body, Quote, Tag,
        InsertBody, SetShell, InsertBodyAndLongTag, InsertTag, InsertQuote
    ],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

/// The home on `disk`, opened or reopened, and its engineer's session.
fn open(disk: &RamDisk) -> (Home<Solids>, Session<Solids>) {
    let config = config().storage(worth_query_open::StoragePolicy {
        max_commit_bytes: 64 << 20,
        ..Default::default()
    });
    let (home, _) = worth_query_open::HomeBuilder::<Solids>::new(RamMedia::new(disk), config)
        .open()
        .unwrap();
    let session = home.session(principal(&home, "engineer", OWNER)).unwrap();
    (home, session)
}

/// The home of `disk` reopened with nothing of it in memory.
fn cold(disk: &RamDisk, home: Home<Solids>) -> (Home<Solids>, Session<Solids>) {
    worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
    home.close().unwrap();
    drop(home);
    open(disk)
}

fn body(shell: Vec<u8>, notes: &str) -> Body {
    Body {
        name: BoundedString::new("body").unwrap(),
        shell: InlineBytes::new(shell).unwrap(),
        notes: BoundedString::new(notes).unwrap(),
    }
}

fn act<A>(session: &Session<Solids>, input: A) -> Result<A::Output, Error>
where
    Solids: worth_query_decl::lowering::Declares<worth_query_decl::lowering::Action, A>,
    A: InstalledAction<Solids, Refusal = Error>
        + worth_query_decl::lowering::WorthAction<Basis = worth_query_decl::lowering::Latest>,
{
    session
        .act(Run::fresh(input))
        .and_then(Acted::executed)
        .map(|(done, _)| done)
}

fn insert(session: &Session<Solids>, row: &Body) -> EntityRef<Body> {
    act(
        session,
        InsertBody {
            name: row.name.clone(),
            shell: row.shell.clone(),
            notes: row.notes.clone(),
        },
    )
    .unwrap()
}

fn sweep(home: &Home<Solids>) -> u64 {
    let limits = ReclaimLimits::UNBOUNDED;
    let report = worth_query_ops::OpsHome::new(home)
        .reclaim_within_budget(limits)
        .unwrap();
    report.objects_removed
}

/// Text of exactly `bytes` bytes, nearly all of it two-byte characters.
fn accented(bytes: usize) -> String {
    let mut text = "a".repeat(bytes % 2);
    text.push_str(&"é".repeat(bytes / 2));
    text
}

fn since(home: &Home<Solids>, before: &MediaCounterSnapshot) -> MediaCounterSnapshot {
    worth_query_ops::OpsHome::new(home)
        .media_counters()
        .since(before)
}

#[test]
fn a_field_reads_back_whole_on_each_side_of_the_threshold_and_across_a_chunk() {
    let disk = RamDisk::new();
    let (home, session) = open(&disk);
    let mut rows = Vec::new();
    for length in [LONG - 1, LONG, LONG + 1] {
        let fill = u8::try_from(length % 251).unwrap();
        rows.push(body(vec![fill; length], &accented(length)));
    }
    // Three-byte characters: one straddles the 64 KiB end of a blob chunk.
    rows.push(body(vec![7; 3 * (64 << 10) + 1], &"€".repeat(30_000)));
    let ids: Vec<_> = rows.iter().map(|row| insert(&session, row)).collect();
    let read = |session: &Session<Solids>| {
        let pinned = session.pin().unwrap();
        (ids.iter().map(|id| pinned.row(*id).unwrap())).collect::<Vec<_>>()
    };
    assert_eq!(read(&session), rows);
    drop(session);
    let (_home, session) = cold(&disk, home);
    assert_eq!(read(&session), rows, "read back cold");
}

#[test]
fn a_cold_rows_long_field_is_read_only_when_it_is_read_and_never_rewritten_as_itself() {
    let disk = RamDisk::new();
    let (home, session) = open(&disk);
    let solid = body(vec![0xCD; SOLID], "wrap cut");
    let small = insert(&session, &body(vec![1; 64], "plate"));
    let big = insert(&session, &solid);
    drop(session);
    let (home, session) = cold(&disk, home);
    let before = worth_query_ops::OpsHome::new(&home).media_counters();
    let pinned = session.pin().unwrap();
    assert!(pinned.exists(big).unwrap());
    let stamp = pinned.stamp(big).unwrap();
    assert_eq!(pinned.row(small).unwrap().shell.as_bytes(), [1; 64]);
    let short = since(&home, &before);
    assert!(short.read_bytes < ROWS_ALONE, "{short:?}");
    assert_eq!(pinned.row(big).unwrap(), solid);
    let whole = since(&home, &before);
    assert!(
        whole.read_bytes >= u64::try_from(SOLID).unwrap(),
        "{whole:?}"
    );

    // The same bytes set again are no change: nothing of them is written.
    let before = worth_query_ops::OpsHome::new(&home).media_counters();
    act(
        &session,
        SetShell {
            body: big,
            shell: solid.shell.clone(),
        },
    )
    .unwrap();
    let rewritten = since(&home, &before);
    assert!(rewritten.write_bytes < ROWS_ALONE, "{rewritten:?}");
    assert_eq!(session.pin().unwrap().stamp(big).unwrap(), stamp);
    worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
    assert_eq!(sweep(&home), 0, "one solid, still read by its row");
}

#[test]
fn a_refused_action_stores_nothing_of_the_long_field_it_wrote() {
    let (home, session) = open(&RamDisk::new());
    let head = session.pin().unwrap().commit();
    let before = worth_query_ops::OpsHome::new(&home).media_counters();
    let refused = act(
        &session,
        InsertBodyAndLongTag {
            shell: InlineBytes::new(vec![9; SOLID]).unwrap(),
            notes: BoundedString::new("refused").unwrap(),
            label: TagLabel::new(accented(LONG)).unwrap(),
        },
    );
    assert!(refused.is_err());
    assert!(since(&home, &before).write_bytes < ROWS_ALONE);
    assert_eq!(session.pin().unwrap().commit(), head);
    worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
    assert_eq!(sweep(&home), 0, "nothing was stored to reclaim");
}

#[test]
fn an_ordered_key_is_admitted_one_byte_short_of_a_long_field_and_refused_at_it() {
    let (_home, session) = open(&RamDisk::new());
    let tag = |bytes: usize| {
        act(
            &session,
            InsertTag {
                label: TagLabel::new(accented(bytes)).unwrap(),
            },
        )
    };
    let kept = tag(LONG - 1).expect("the longest key a row holds in place");
    let head = session.pin().unwrap().commit();
    let refused = tag(LONG).map(|_| ()).unwrap_err();
    assert!(refused.to_string().contains("budget"), "{refused}");
    let pinned = session.pin().unwrap();
    assert_eq!(pinned.commit(), head, "the refused key left the head");
    assert_eq!(pinned.row(kept).unwrap().label.as_str().len(), LONG - 1);
}

#[test]
fn a_long_field_is_kept_while_history_or_a_pin_reads_it_and_then_reclaimed_whole() {
    let config = config().delivery(worth_query_open::DeliveryPolicy {
        recent_steps: 1,
        ..Default::default()
    });
    let (home, _) =
        worth_query_open::HomeBuilder::<Solids>::new(RamMedia::new(&RamDisk::new()), config)
            .open()
            .unwrap();
    let session = home.session(principal(&home, "engineer", OWNER)).unwrap();
    let branches = session.branches();
    let (first, second) = (vec![1; 10 * LONG], vec![2; 10 * LONG]);
    let row = insert(&session, &body(first.clone(), "first"));
    let before = branches.create("before").unwrap();
    let overwrite = InlineBytes::new(second.clone()).unwrap();
    act(
        &session,
        SetShell {
            body: row,
            shell: overwrite,
        },
    )
    .unwrap();
    let after = branches.create("after").unwrap();
    let shell = |session: &Session<Solids>| session.pin().unwrap().row(row).unwrap().shell.to_vec();
    session
        .history()
        .undo(&session.branch_head().unwrap())
        .unwrap();
    assert_eq!(shell(&session), first);
    session
        .history()
        .redo(&session.branch_head().unwrap())
        .unwrap();
    assert_eq!(shell(&session), second);

    // Leave each shell to its named branch alone: undo both steps, and
    // cut the redo line with an unrelated step, itself undone.
    session
        .history()
        .undo(&session.branch_head().unwrap())
        .unwrap();
    session
        .history()
        .undo(&session.branch_head().unwrap())
        .unwrap();
    insert(&session, &body(vec![3; 64], "unrelated"));
    session
        .history()
        .undo(&session.branch_head().unwrap())
        .unwrap();
    worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
    assert_eq!(sweep(&home), 0, "each branch reads its shell");

    branches.switch(after).unwrap();
    let pinned = session.pin().unwrap();
    assert_eq!(pinned.row(row).unwrap().shell.to_vec(), second);
    branches.switch(before).unwrap();
    branches.delete("after").unwrap();
    assert_eq!(sweep(&home), 0, "the pin holds the deleted branch's shell");
    drop(pinned);
    assert_eq!(sweep(&home), 1, "the overwriting shell, read by nothing");
    assert_eq!(shell(&session), first);
    branches.switch(MAIN).unwrap();
    branches.delete("before").unwrap();
    assert_eq!(sweep(&home), 1, "and the overwritten one");
    assert_eq!(sweep(&home), 0);
}

/// What a viewer refused the cost is handed for a quote whose cost is
/// `cost` bytes, read cold, and what the read moved.
fn refused_view(cost: usize) -> (String, Disclosed<InlineBytes<{ 32 << 20 }>>, u64) {
    let disk = RamDisk::new();
    let (home, session) = open(&disk);
    let quote = act(
        &session,
        InsertQuote {
            name: BoundedString::new("wrap cut").unwrap(),
            cost: InlineBytes::new(vec![0xC0; cost]).unwrap(),
        },
    )
    .unwrap();
    drop(session);
    let (home, _) = cold(&disk, home);
    let viewer = home.session(principal(&home, "viewer", VIEWER)).unwrap();
    let before = worth_query_ops::OpsHome::new(&home).media_counters();
    let pinned = viewer.pin().unwrap();
    let seen = pinned.view(quote).unwrap();
    let stamp = pinned.stamp(quote).unwrap();
    let moved = since(&home, &before).read_bytes;
    (
        format!("{} {stamp:?}", seen.name.as_str()),
        seen.cost,
        moved,
    )
}

#[test]
fn a_reader_refused_a_long_field_sees_what_its_twin_sees_and_opens_no_blob() {
    let (short, short_cost, short_moved) = refused_view(64);
    let (long, long_cost, long_moved) = refused_view(SOLID);
    assert_eq!(short, long);
    assert_eq!(
        (&short_cost, &long_cost),
        (&Disclosed::Withheld, &Disclosed::Withheld)
    );
    assert!(short_moved < ROWS_ALONE && long_moved < ROWS_ALONE);
}

#[test]
fn an_independent_copy_of_a_home_carries_its_long_fields() {
    let (home, session) = open(&RamDisk::new());
    let solid = body(vec![3; 10 * LONG], &accented(3 * LONG));
    let row = insert(&session, &solid);
    worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
    let who = session.principal();
    let config = HomeConfig::new(
        HomeId::from_bytes([54; 16]),
        clock(),
        CursorKey::new([5; 32]),
    );
    let (copy, _) = worth_query_ops::OpsHome::new(&home)
        .environment_fork(RamMedia::new(&RamDisk::new()), config)
        .unwrap();
    drop(session);
    home.close().unwrap();
    drop(home);
    let reader = copy.session(who).unwrap();
    assert_eq!(reader.pin().unwrap().row(row).unwrap(), solid);
    worth_query_ops::OpsHome::new(&copy).checkpoint().unwrap();
    assert_eq!(sweep(&copy), 0);
}
