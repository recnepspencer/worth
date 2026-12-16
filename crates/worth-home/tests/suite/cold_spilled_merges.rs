//! A merge weighs a long field by its reference and never opens its blob.
//! With every blob of a cold home rotted on disk, last-writer-wins breaks
//! an equal-stamp tie, an additive set merges long members and a
//! three-way merge keeps a long field beside an edited sibling; each
//! direction of each merge lands the same fields.

use worth_authz::FieldPolicy;
use worth_home::{ForkNote, Home, MergeOptions};
use worth_id::{BranchId, EntityId, SchemaAspectId};
use worth_relational::{
    AspectDecl, AspectMerge, DurabilityPolicy, Schema, MAIN, SPILL_THRESHOLD_BYTES,
};
use worth_store::{Media, RamDisk, RamMedia};
use worth_value::Value;

use super::fixture::{clock, open, NODE, SCOPE};

const SEGMENTS: &str = "blobs/segments";
/// `[value]`, last writer wins.
const LATEST: SchemaAspectId = SchemaAspectId::new(1);
/// `[member...]`, an additive set.
const TAGS: SchemaAspectId = SchemaAspectId::new(2);
/// `[body: Text, revision: Int]`, three-way.
const DOC: SchemaAspectId = SchemaAspectId::new(3);
/// `[title: Int]`, three-way.
const TITLE: SchemaAspectId = SchemaAspectId::new(4);

fn schema() -> Schema {
    let open =
        |id, fields: &[FieldPolicy], merge| AspectDecl::fields(id, NODE, fields).merged(merge);
    Schema::builder()
        .table(NODE)
        .aspect(open(
            LATEST,
            &[FieldPolicy::Open],
            AspectMerge::LastWriterWins,
        ))
        .aspect(open(TAGS, &[FieldPolicy::Open], AspectMerge::AdditiveSet))
        .aspect(open(DOC, &[FieldPolicy::Open; 2], AspectMerge::ThreeWay))
        .aspect(open(TITLE, &[FieldPolicy::Open], AspectMerge::ThreeWay))
        .build()
        .unwrap()
}

/// A long text of `fill`, whose blob is found on disk by its bytes.
fn long(fill: u8) -> Value {
    Value::text(String::from_utf8(vec![fill; SPILL_THRESHOLD_BYTES + 1]).unwrap())
}

fn put(home: &Home, branch: BranchId, node: EntityId, aspect: SchemaAspectId, cell: Vec<Value>) {
    home.act(branch, |tx| tx.put(node, aspect, cell)).unwrap();
}

/// The bytes of the blob `fill` fills, damaged: where, and what they were.
fn rot(disk: &RamDisk, fill: u8) -> (String, usize, Vec<u8>) {
    let needle = [fill; 64];
    for file in RamMedia::new(disk).list(SEGMENTS).unwrap() {
        let name = format!("{SEGMENTS}/{file}");
        let bytes = disk.contents(&name).unwrap();
        if let Some(at) = bytes.windows(needle.len()).position(|run| run == needle) {
            assert!(disk.corrupt(&name, at, b"rot"));
            return (name, at, bytes[at..at + 3].to_vec());
        }
    }
    panic!("no stored blob is filled with {fill}");
}

/// The node's `read` aspect on the target, once the branches `world`
/// writes are merged into `MAIN` (`into_main`) or the other way, cold and
/// with the blobs `fills` fill rotted; they are healed for the read.
fn merged(
    world: impl Fn(&Home, EntityId) -> BranchId,
    read: SchemaAspectId,
    fills: &[u8],
    into_main: bool,
) -> Option<Vec<Value>> {
    let (disk, time) = (RamDisk::new(), clock());
    let home = open(&disk, schema(), &time);
    let node = home.act(MAIN, |tx| tx.create(NODE, 0, SCOPE)).unwrap().0;
    let fork = world(&home, node);
    home.checkpoint().unwrap();
    home.close().unwrap();
    drop(home);
    let home = open(&disk, schema(), &time);
    let rotted: Vec<_> = fills.iter().map(|fill| rot(&disk, *fill)).collect();
    let (target, source) = if into_main {
        (MAIN, fork)
    } else {
        (fork, MAIN)
    };
    let done = home.merge_branch(target, source, &MergeOptions::default(), None);
    done.expect("the merge reads no blob");
    for (name, at, bytes) in rotted {
        assert!(disk.corrupt(&name, at, &bytes));
    }
    home.begin(target, None).unwrap().get(node, read).unwrap()
}

fn fork(home: &Home) -> BranchId {
    home.fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap()
}

fn sorted(cell: Option<Vec<Value>>) -> Vec<Value> {
    let mut members = cell.unwrap_or_default();
    members.sort_by_key(|value| format!("{value:?}"));
    members
}

#[test]
fn last_writer_wins_breaks_an_equal_stamp_tie_between_cold_long_values_either_way() {
    let world = |home: &Home, node| {
        put(home, MAIN, node, LATEST, vec![long(b'a')]);
        let fork = fork(home);
        put(home, MAIN, node, LATEST, vec![long(b'b')]);
        put(home, fork, node, LATEST, vec![long(b'c')]);
        let clock = |branch| home.begin(branch, None).unwrap().commit_clock().unwrap();
        assert_eq!(clock(MAIN), clock(fork), "one stamp on both sides");
        fork
    };
    let fills = *b"abc";
    let into_main = merged(world, LATEST, &fills, true).unwrap();
    assert_eq!(merged(world, LATEST, &fills, false).unwrap(), into_main);
    assert!(into_main == [long(b'b')] || into_main == [long(b'c')]);
}

#[test]
fn an_additive_set_merges_cold_long_members_either_way() {
    let world = |home: &Home, node| {
        put(home, MAIN, node, TAGS, vec![long(b'd')]);
        let fork = fork(home);
        put(home, MAIN, node, TAGS, vec![long(b'd'), long(b'e')]);
        put(home, fork, node, TAGS, vec![long(b'f')]);
        fork
    };
    let fills = *b"def";
    let into_main = sorted(merged(world, TAGS, &fills, true));
    assert_eq!(into_main, sorted(Some(vec![long(b'e'), long(b'f')])));
    assert_eq!(sorted(merged(world, TAGS, &fills, false)), into_main);
}

#[test]
fn a_three_way_merge_keeps_an_unchanged_cold_long_field_beside_its_edited_sibling() {
    let world = |home: &Home, node| {
        put(home, MAIN, node, DOC, vec![long(b'g'), Value::Int(1)]);
        put(home, MAIN, node, TITLE, vec![Value::Int(1)]);
        let fork = fork(home);
        put(home, MAIN, node, TITLE, vec![Value::Int(2)]);
        put(home, fork, node, DOC, vec![long(b'g'), Value::Int(2)]);
        fork
    };
    let both = |into_main| {
        let doc = merged(world, DOC, b"g", into_main);
        let title = merged(world, TITLE, b"g", into_main);
        (doc, title)
    };
    let into_main = both(true);
    assert_eq!(
        into_main,
        (
            Some(vec![long(b'g'), Value::Int(2)]),
            Some(vec![Value::Int(2)])
        )
    );
    assert_eq!(both(false), into_main);
}
