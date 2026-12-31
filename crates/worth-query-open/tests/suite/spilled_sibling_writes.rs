//! A write of a row whose long field is cold decides that field by its
//! reference. Setting a field beside it, putting the row back with it
//! unchanged, or a writer refused it trying either, reads none of its
//! bytes; clearing it or putting new bytes in its place still lands.

use worth_query_decl::{
    worth_program, Ability, BoundedString, BranchAuthorization, EntityId, EntityRef, InlineBytes,
    RebacPolicy, WorthEntity,
};
use worth_query_host::{Acted, Draft, Error, Home, Run, SnapshotRead};
use worth_query_open::{RamDisk, RamMedia};
use worth_query_ops::MediaCounterSnapshot;

use super::fixture::{config, principal, OWNER, VIEWER};

/// A solid body's shell: 25.8 MB.
const SOLID: usize = 25_800_000;
/// A sketch stored outside its row: four times the least that is.
const SKETCH: usize = 64 << 10;
/// More than any read or write of rows alone moves, and far less than a
/// sketch, let alone a solid.
const ROWS_ALONE: u64 = 32 << 10;

#[derive(Clone, Debug, PartialEq, WorthEntity)]
#[worth(name = "sibling.part")]
pub struct Part {
    pub name: BoundedString<128>,
    pub shell: InlineBytes<{ 32 << 20 }>,
    pub sketch: Option<InlineBytes<{ 32 << 20 }>>,
    #[worth(sensitive)]
    pub cost: InlineBytes<{ 32 << 20 }>,
}

#[worth_query_host::action(name = "sibling.insert_part", writes(Part))]
pub fn insert_part(
    d: &mut Draft<'_, Parts, InsertPart>,
    name: BoundedString<128>,
    shell: InlineBytes<{ 32 << 20 }>,
    sketch: Option<InlineBytes<{ 32 << 20 }>>,
    cost: InlineBytes<{ 32 << 20 }>,
) -> Result<EntityRef<Part>, Error> {
    d.insert(Part {
        name,
        shell,
        sketch,
        cost,
    })
}

#[worth_query_host::action(name = "sibling.set_name", writes(Part))]
pub fn set_name(
    d: &mut Draft<'_, Parts, SetName>,
    row: EntityRef<Part>,
    name: BoundedString<128>,
) -> Result<(), Error> {
    d.set(row, Part::NAME, name)
}

#[worth_query_host::action(name = "sibling.set_sketch", writes(Part))]
pub fn set_sketch(
    d: &mut Draft<'_, Parts, SetSketch>,
    row: EntityRef<Part>,
    sketch: Option<InlineBytes<{ 32 << 20 }>>,
) -> Result<(), Error> {
    d.set(row, Part::SKETCH, sketch)
}

#[worth_query_host::action(name = "sibling.set_cost", writes(Part))]
pub fn set_cost(
    d: &mut Draft<'_, Parts, SetCost>,
    row: EntityRef<Part>,
    cost: InlineBytes<{ 32 << 20 }>,
) -> Result<(), Error> {
    d.set(row, Part::COST, cost)
}

#[worth_query_host::action(name = "sibling.set_all", writes(Part))]
pub fn set_all(
    d: &mut Draft<'_, Parts, SetAll>,
    row: EntityRef<Part>,
    name: BoundedString<128>,
    shell: InlineBytes<{ 32 << 20 }>,
    sketch: Option<InlineBytes<{ 32 << 20 }>>,
    cost: InlineBytes<{ 32 << 20 }>,
) -> Result<(), Error> {
    d.set(row, Part::NAME, name)?;
    d.set(row, Part::SHELL, shell)?;
    d.set(row, Part::SKETCH, sketch)?;
    d.set(row, Part::COST, cost)
}

worth_program! {
    pub struct Parts;
    name: "sibling.parts",
    version: 1,


    declare: [Part, InsertPart, SetName, SetSketch, SetCost, SetAll],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

/// A writer refused the cost: it may read and write the rest.
const CLERK: &[Ability] = &[Ability::Read, Ability::Write];

fn open(disk: &RamDisk) -> Home<Parts> {
    let config = config().storage(worth_query_open::StoragePolicy {
        max_commit_bytes: 64 << 20,
        ..Default::default()
    });
    worth_query_open::HomeBuilder::<Parts>::new(RamMedia::new(disk), config)
        .open()
        .unwrap()
        .0
}

/// The home on `disk` reopened with nothing of it in memory.
fn cold(disk: &RamDisk, home: Home<Parts>) -> Home<Parts> {
    worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
    home.close().unwrap();
    drop(home);
    open(disk)
}

fn bytes(fill: u8, len: usize) -> InlineBytes<{ 32 << 20 }> {
    InlineBytes::new(vec![fill; len]).unwrap()
}

fn part(name: &str, cost: usize) -> Part {
    Part {
        name: BoundedString::new(name).unwrap(),
        shell: bytes(0x5E, SOLID),
        sketch: Some(bytes(0x5C, SKETCH)),
        cost: bytes(0xC0, cost),
    }
}

/// Row `row` as the engineer `owner` reads it, its cost included.
fn read(home: &Home<Parts>, owner: EntityId, row: EntityRef<Part>) -> Part {
    let seen = home
        .session(owner)
        .unwrap()
        .pin()
        .unwrap()
        .view(row)
        .unwrap();
    Part {
        name: seen.name,
        shell: seen.shell,
        sketch: seen.sketch,
        cost: seen.cost.present().unwrap().clone(),
    }
}

/// What `write` moved of the home's media.
fn moved<T>(home: &Home<Parts>, write: impl FnOnce() -> T) -> (T, MediaCounterSnapshot) {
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
fn writes_beside_a_cold_long_field_or_of_it_as_stored_read_none_of_it() {
    let disk = RamDisk::new();
    let home = open(&disk);
    let owner = principal(&home, "engineer", OWNER);
    let session = home.session(owner).unwrap();
    let p = part("wrap cut", 64);
    let row = session
        .act(Run::fresh(InsertPart {
            name: p.name,
            shell: p.shell,
            sketch: p.sketch,
            cost: p.cost,
        }))
        .and_then(Acted::executed)
        .unwrap()
        .0;
    drop(session);
    let home = cold(&disk, home);
    let session = home.session(owner).unwrap();

    let renamed = BoundedString::new("wrap cut b").unwrap();
    let (done, set) = moved(&home, || {
        session
            .act(Run::fresh(SetName {
                row,
                name: renamed.clone(),
            }))
            .and_then(Acted::executed)
    });
    done.unwrap();
    assert!(set.read_bytes < ROWS_ALONE, "{set:?}");
    let mut kept = part("wrap cut c", 64);
    let (done, put) = moved(&home, || {
        session
            .act(Run::fresh(SetAll {
                row,
                name: kept.name.clone(),
                shell: kept.shell.clone(),
                sketch: kept.sketch.clone(),
                cost: kept.cost.clone(),
            }))
            .and_then(Acted::executed)
    });
    done.unwrap();
    assert!(put.read_bytes < ROWS_ALONE, "{put:?}");
    assert!(put.write_bytes < ROWS_ALONE, "{put:?}");
    assert_eq!(read(&home, owner, row), kept);

    // Clearing the cold sketch, and new shell bytes, are changes all the same.
    drop(session);
    let home = cold(&disk, home);
    let session = home.session(owner).unwrap();
    session
        .act(Run::fresh(SetSketch { row, sketch: None }))
        .and_then(Acted::executed)
        .unwrap();
    kept.sketch = None;
    assert_eq!(read(&home, owner, row), kept);
    kept.shell = bytes(0x5F, SOLID);
    session
        .act(Run::fresh(SetAll {
            row,
            name: kept.name.clone(),
            shell: kept.shell.clone(),
            sketch: kept.sketch.clone(),
            cost: kept.cost.clone(),
        }))
        .and_then(Acted::executed)
        .unwrap();
    drop(session);
    let home = cold(&disk, home);
    assert_eq!(read(&home, owner, row), kept);
}

/// What a clerk refused the cost, and a viewer who may write nothing, get
/// from writing a quote whose cost is `cost` bytes, read cold, and the
/// media reads it took.
fn refused_writes(cost: usize) -> (String, u64, u64) {
    let disk = RamDisk::new();
    let home = open(&disk);
    let owner = principal(&home, "engineer", OWNER);
    let clerk = principal(&home, "clerk", CLERK);
    let viewer = principal(&home, "viewer", VIEWER);
    let session = home.session(owner).unwrap();
    let p = part("wrap cut", cost);
    let row = session
        .act(Run::fresh(InsertPart {
            name: p.name,
            shell: p.shell,
            sketch: p.sketch,
            cost: p.cost,
        }))
        .and_then(Acted::executed)
        .unwrap()
        .0;
    drop(session);
    let home = cold(&disk, home);
    let attempt = |who: EntityId, row: EntityRef<Part>| {
        let session = home.session(who).unwrap();
        let named = session
            .act(Run::fresh(SetName {
                row,
                name: BoundedString::new("renamed").unwrap(),
            }))
            .and_then(Acted::executed)
            .map(|(v, _)| v);
        let costed = session
            .act(Run::fresh(SetCost {
                row,
                cost: bytes(1, 1),
            }))
            .and_then(Acted::executed)
            .map(|(v, _)| v);
        let whole = part("put", 1);
        let put = session
            .act(Run::fresh(SetAll {
                row,
                name: whole.name,
                shell: whole.shell,
                sketch: whole.sketch,
                cost: whole.cost,
            }))
            .and_then(Acted::executed)
            .map(|(v, _)| v);
        format!("{named:?} {costed:?} {put:?}")
    };
    let (answers, reads) = moved(&home, || {
        format!("{} | {}", attempt(viewer, row), attempt(clerk, row))
    });
    (answers, reads.reads, reads.read_bytes)
}

#[test]
fn a_writer_refused_a_long_field_is_answered_as_for_a_short_one_and_reads_none_of_it() {
    let (short, short_reads, short_bytes) = refused_writes(64);
    let (long, long_reads, long_bytes) = refused_writes(SOLID);
    assert_eq!(short, long);
    assert_eq!(short_reads, long_reads);
    assert!(
        short_bytes < ROWS_ALONE && long_bytes < ROWS_ALONE,
        "{long_bytes}"
    );
}
