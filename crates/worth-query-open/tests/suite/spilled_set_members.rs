//! An additive set's members are stored in one order, whoever writes them:
//! a merge of two branches' long members and a writer putting the same set
//! again leave one cell. So after the merge is checkpointed and reopened,
//! putting back the set it left is no change: the row keeps its stamp and
//! no member's bytes are published again.

use std::collections::BTreeSet;

use worth_query_decl::{
    worth_program, BoundedString, BranchAuthorization, EntityRef, RebacPolicy, WorthEntity,
};
use worth_query_host::{Acted, Draft, Error, Home, Run, SnapshotRead, MAIN};
use worth_query_open::{RamDisk, RamMedia};
use worth_query_ops::MediaCounterSnapshot;

use super::fixture::{config, principal, OWNER};

/// A member stored outside its row: the least that is.
const LONG: usize = 16 << 10;
/// Less than one long member: what a write moves that publishes none.
const ROWS_ALONE: u64 = 12 << 10;

type Member = BoundedString<{ 32 << 10 }>;

#[derive(Clone, Debug, PartialEq, WorthEntity)]
#[worth(name = "setmembers.drawing")]
pub struct Drawing {
    pub name: BoundedString<64>,
    #[worth(merge = "additive_set")]
    pub notes: BTreeSet<Member>,
}

#[worth_query_host::action(name = "setmembers.insert_drawing", writes(Drawing))]
pub fn insert_drawing(
    d: &mut Draft<'_, Drawings, InsertDrawing>,
    name: BoundedString<64>,
    notes: BTreeSet<Member>,
) -> Result<EntityRef<Drawing>, Error> {
    d.insert(Drawing { name, notes })
}

#[worth_query_host::action(name = "setmembers.set_notes", writes(Drawing))]
pub fn set_notes(
    d: &mut Draft<'_, Drawings, SetNotes>,
    row: EntityRef<Drawing>,
    notes: BTreeSet<Member>,
) -> Result<(), Error> {
    d.set(row, Drawing::NOTES, notes)
}

#[worth_query_host::action(name = "setmembers.set_all", writes(Drawing))]
pub fn set_all(
    d: &mut Draft<'_, Drawings, SetAll>,
    row: EntityRef<Drawing>,
    name: BoundedString<64>,
    notes: BTreeSet<Member>,
) -> Result<(), Error> {
    d.set(row, Drawing::NAME, name)?;
    d.set(row, Drawing::NOTES, notes)
}

worth_program! {
    pub struct Drawings;
    name: "setmembers.drawings",
    version: 1,


    declare: [Drawing, InsertDrawing, SetNotes, SetAll],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn open(disk: &RamDisk) -> Home<Drawings> {
    let config = config().storage(worth_query_open::StoragePolicy {
        max_commit_bytes: 16 << 20,
        ..Default::default()
    });
    worth_query_open::HomeBuilder::<Drawings>::new(RamMedia::new(disk), config)
        .open()
        .unwrap()
        .0
}

/// A long member of `fill` bytes, or a short one naming it.
fn member(fill: u8, long: bool) -> Member {
    let text = match long {
        true => char::from(fill).to_string().repeat(LONG),
        false => format!("short {}", char::from(fill)),
    };
    Member::new(&text).unwrap()
}

fn notes(fills: &[u8], long: bool) -> BTreeSet<Member> {
    fills.iter().map(|fill| member(*fill, long)).collect()
}

/// What `write` moved of the home's media.
fn moved<T>(home: &Home<Drawings>, write: impl FnOnce() -> T) -> (T, MediaCounterSnapshot) {
    let before = worth_query_ops::OpsHome::new(home).media_counters();
    let done = write();
    (
        done,
        worth_query_ops::OpsHome::new(home)
            .media_counters()
            .since(&before),
    )
}

#[test]
fn putting_back_a_merged_set_of_long_members_after_reopen_is_no_change() {
    let disk = RamDisk::new();
    let home = open(&disk);
    let owner = principal(&home, "drafter", OWNER);
    let session = home.session(owner).unwrap();
    let base = notes(b"m", false);
    let plan_name = BoundedString::new("plan").unwrap();
    let row: EntityRef<Drawing> = session
        .act(Run::fresh(InsertDrawing {
            name: plan_name.clone(),
            notes: base.clone(),
        }))
        .and_then(Acted::executed)
        .unwrap()
        .0;

    // Each branch adds long members, and one adds a short one beside them:
    // eight long members land in an order no digest happens to share.
    let ours: BTreeSet<_> = (base.iter().cloned())
        .chain(notes(b"abcd", true))
        .chain(notes(b"z", false))
        .collect();
    let theirs: BTreeSet<_> = base.iter().cloned().chain(notes(b"efgh", true)).collect();
    let fork = session.branches().create("fork").unwrap();
    session.branches().switch(fork).unwrap();
    session
        .act(Run::fresh(SetNotes {
            row,
            notes: theirs.clone(),
        }))
        .and_then(Acted::executed)
        .unwrap();
    session.branches().switch(MAIN).unwrap();
    session
        .act(Run::fresh(SetNotes {
            row,
            notes: ours.clone(),
        }))
        .and_then(Acted::executed)
        .unwrap();
    let branches = session.branches();
    let digest = (branches.review(worth_query_host::ReviewTarget::Merge(fork)))
        .unwrap()
        .digest()
        .unwrap();
    (branches.merge_branch(fork, Some(digest), None)).unwrap();
    let merged: BTreeSet<_> = ours.union(&theirs).cloned().collect();
    assert_eq!(merged.len(), 10);
    drop(session);

    worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
    home.close().unwrap();
    drop(home);
    let home = open(&disk);
    let session = home.session(owner).unwrap();
    let stamped = || session.pin().unwrap().stamp(row).unwrap();
    let before = stamped();
    assert!(before.is_some());

    let (done, set) = moved(&home, || {
        session
            .act(Run::fresh(SetNotes {
                row,
                notes: merged.clone(),
            }))
            .and_then(Acted::executed)
    });
    done.unwrap();
    assert_eq!(stamped(), before, "a set put back as merged moves the row");
    assert!(set.write_bytes < ROWS_ALONE, "{set:?}");
    let (done, put) = moved(&home, || {
        session
            .act(Run::fresh(SetAll {
                row,
                name: plan_name.clone(),
                notes: merged.clone(),
            }))
            .and_then(Acted::executed)
    });
    done.unwrap();
    assert_eq!(stamped(), before, "a row put back as merged moves the row");
    assert!(put.write_bytes < ROWS_ALONE, "{put:?}");
    assert_eq!(session.pin().unwrap().view(row).unwrap().notes, merged);
}
