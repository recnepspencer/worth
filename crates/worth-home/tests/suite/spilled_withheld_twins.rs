//! A long withheld field is no more observable than a short one. Twin
//! homes differ only in a field the reader may not read: 64 bytes in one,
//! and in the other long, spilled and its blob rotted on disk. Across a
//! cold reopen the reader's reads, history, merge review (last-writer-wins
//! tied on that field) and live wakes answer alike, and none fails.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use worth_authz::{Ability, FieldPolicy};
use worth_home::{ForkNote, Home};
use worth_id::{BranchId, CommitId, EntityId, SchemaAspectId};
use worth_relational::{
    AspectDecl, DurabilityPolicy, MergeLaw, Resolutions, Schema, Tx, MAIN, SPILL_THRESHOLD_BYTES,
};
use worth_store::{Media, RamDisk, RamMedia};
use worth_value::{InlineBytes, Value};

use super::fixture::unbounded_work;
use super::fixture::{admit, clock, lifecycle, open, principal, told, NODE, SCOPE};

const SEGMENTS: &str = "blobs/segments";
/// Reads `SHOWN`, never `WITHHELD`.
const READER: u64 = 40;
/// `[sensitive: Bytes]`, last writer wins.
const WITHHELD: SchemaAspectId = SchemaAspectId::new(40);
/// `[open: Int]`, three-way.
const SHOWN: SchemaAspectId = SchemaAspectId::new(41);

fn schema() -> Schema {
    let field = |id, policy| AspectDecl::fields(id, NODE, &[policy]);
    Schema::builder()
        .table(NODE)
        .aspect(field(WITHHELD, FieldPolicy::Sensitive).merged(MergeLaw::LastWriterWins))
        .aspect(field(SHOWN, FieldPolicy::Open).merged(MergeLaw::ThreeWay))
        .build()
        .unwrap()
}

/// Damages the stored bytes of the blob `fill` fills.
fn rot(disk: &RamDisk, fill: u8) {
    let needle = [fill; 64];
    for file in RamMedia::new(disk).list(SEGMENTS).unwrap() {
        let name = format!("{SEGMENTS}/{file}");
        let bytes = disk.contents(&name).unwrap();
        if let Some(at) = bytes.windows(needle.len()).position(|run| run == needle) {
            assert!(disk.corrupt(&name, at, b"rot"));
            return;
        }
    }
    panic!("no stored blob is filled with {fill}");
}

struct Twin {
    home: Home,
    node: EntityId,
    fork: BranchId,
    long: bool,
    /// Every head the twin committed, so its answers name commits by order.
    commits: Vec<CommitId>,
}

impl Twin {
    /// The withheld value `fill` fills: long in the long twin.
    fn withheld(&self, fill: u8) -> Vec<Value> {
        let length = if self.long { SPILL_THRESHOLD_BYTES } else { 64 };
        vec![Value::Bytes(
            InlineBytes::try_new(vec![fill; length]).unwrap(),
        )]
    }

    /// Commits `cells` of the node on `branch` as one write.
    fn put(&mut self, branch: BranchId, cells: &[(SchemaAspectId, Vec<Value>)]) {
        let node = self.node;
        let write = |tx: &mut Tx| {
            for (aspect, cell) in cells {
                tx.put(node, *aspect, cell.clone())?;
            }
            Ok(())
        };
        self.home.act(branch, write).unwrap();
        self.commits.push(self.home.branch(branch).unwrap().head());
    }

    fn named(&self, commit: &CommitId) -> Option<usize> {
        self.commits.iter().position(|known| known == commit)
    }
}

/// A twin whose node was written on `MAIN`, then forked: its withheld
/// field rewritten on each branch at one stamp, its open field only on the
/// fork. Reopened cold, with every withheld blob rotted.
fn twin(long: bool) -> Twin {
    let (disk, time) = (RamDisk::new(), clock());
    let home = open(&disk, schema(), &time);
    let reader = principal(READER);
    admit(&home, reader, SCOPE, &[Ability::Read]);
    let node = home.act(MAIN, |tx| tx.create(NODE, 0, SCOPE)).unwrap().0;
    let head = home.branch(MAIN).unwrap().head();
    let mut twin = Twin {
        home,
        node,
        fork: MAIN,
        long,
        commits: vec![head],
    };
    let base = twin.withheld(b'a');
    twin.put(MAIN, &[(SHOWN, vec![Value::Int(1)]), (WITHHELD, base)]);
    let fork = twin
        .home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None);
    twin.fork = fork.unwrap();
    let fork = twin.fork;
    twin.home
        .act(MAIN, |tx| lifecycle(tx, reader, fork))
        .unwrap();
    twin.commits.push(twin.home.branch(MAIN).unwrap().head());
    let (main, forked) = (twin.withheld(b'b'), twin.withheld(b'c'));
    twin.put(MAIN, &[(WITHHELD, main)]);
    twin.put(fork, &[(SHOWN, vec![Value::Int(2)]), (WITHHELD, forked)]);
    let clock = |branch| twin.home.begin(branch, None).unwrap().commit_clock();
    assert_eq!(
        clock(MAIN).unwrap(),
        clock(fork).unwrap(),
        "the rewrites tie"
    );
    twin.home.checkpoint().unwrap();
    twin.home.close().unwrap();
    let Twin { home, commits, .. } = twin;
    drop(home);
    let home = open(&disk, schema(), &time);
    let twin = Twin {
        home,
        node,
        fork,
        long,
        commits,
    };
    for fill in b"abc".iter().filter(|_| long) {
        rot(&disk, *fill);
    }
    let owned = twin.home.begin(MAIN, None).unwrap().get(node, WITHHELD);
    assert_eq!(
        owned.is_err(),
        long,
        "only the long twin's blobs are rotted"
    );
    twin
}

/// What the reader is told on both branches: each read, the history of
/// both fields, and the review of the merge either way.
fn answers(twin: &Twin) -> Vec<String> {
    let reader = principal(READER);
    let mut seen = Vec::new();
    for branch in [MAIN, twin.fork] {
        let view = twin.home.view(branch, reader, None).unwrap();
        let first = twin.home.view(branch, reader, Some(twin.commits[0]));
        seen.extend([
            format!("{:?}", view.get(twin.node, WITHHELD).unwrap()),
            format!("{:?}", view.get(twin.node, SHOWN).unwrap()),
            format!("{:?}", view.stamp(twin.node).unwrap()),
            format!("{:?}", view.entities(NODE, None).unwrap()),
            format!("{:?}", view.diff_from(&first.unwrap()).unwrap()),
        ]);
        for aspect in [WITHHELD, SHOWN] {
            let why = view.why_changed(twin.node, aspect, 10).unwrap();
            let why: Vec<_> = why.iter().map(|commit| twin.named(commit)).collect();
            seen.push(format!("{why:?}"));
        }
    }
    for pair in [(MAIN, twin.fork), (twin.fork, MAIN)] {
        let plan = Resolutions::new();
        let review = twin
            .home
            .ref_transaction(pair.0, reader.into())
            .review_merge(
                pair.1,
                &plan,
                reader,
                &Default::default(),
                &unbounded_work(),
            );
        let (landing, readiness) = review.unwrap();
        let preview = landing.preview;
        seen.push(format!(
            "{:?} {} {} {:?} {readiness:?}",
            preview.conflicts, preview.fast_forward, preview.up_to_date, landing.landed
        ));
    }
    seen
}

/// What the reader's subscriptions to `MAIN` are told, all of it and its
/// open field in `3..=3`, as the open field moves and then the withheld
/// one alone; and how often they woke.
fn wakes(twin: &mut Twin) -> Vec<String> {
    let reader = principal(READER);
    let all = twin.home.subscribe(MAIN, reader).unwrap();
    let ranged = twin.home.subscribe_range(MAIN, reader, SHOWN, 0, (3, 3));
    let ranged = ranged.unwrap();
    let woken = Arc::new(AtomicUsize::new(0));
    for subscription in [&all, &ranged] {
        let woken = woken.clone();
        let wake = move || {
            woken.fetch_add(1, Ordering::SeqCst);
        };
        subscription.on_dirty(wake).unwrap();
    }
    twin.put(MAIN, &[(SHOWN, vec![Value::Int(3)])]);
    let moved = twin.withheld(b'd');
    twin.put(MAIN, &[(WITHHELD, moved)]);
    let mut seen = Vec::new();
    for subscription in [&all, &ranged] {
        let (changes, lagged) = told(subscription);
        let told: Vec<_> = changes
            .iter()
            .map(|change| (change.branch, twin.named(&change.head)))
            .collect();
        seen.push(format!("{told:?} {lagged}"));
    }
    seen.push(woken.load(Ordering::SeqCst).to_string());
    seen
}

#[test]
fn a_reader_cannot_tell_a_rotted_long_withheld_field_from_a_short_one() {
    let (mut short, mut long) = (twin(false), twin(true));
    assert_eq!(answers(&long), answers(&short));
    let woken = wakes(&mut short);
    assert_eq!(wakes(&mut long), woken);
    assert_eq!(answers(&long), answers(&short), "after the moves too");
    assert_eq!(woken.last().unwrap(), "2", "the open move wakes each once");
}
