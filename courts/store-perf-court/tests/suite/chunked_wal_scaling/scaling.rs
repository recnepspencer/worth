//! 10x the spilled bytes costs a small read or commit nothing. A store
//! holds `n` entities, each a 64 B page beside a 256 KiB spilled shell its
//! commit charges; behind 1, 10 and 100 checkpoints a cold reopen then
//! reads one entity's 64 B page and commits 64 B. Ten times the entities
//! may cost at most 1.1x the allocations, peak heap and media operations
//! of one times, and neither touches the blob store at all.

use std::path::Path;

use store_perf_court::{allocations_during, peak_bytes_during, MediaTally, TalliedMedia};
use worth_store::{BlobCharges, PageRef, Store};

use super::{commit, files, noise, open};
use crate::scratch_dir;

/// The checkpoints a cold reopen is measured behind.
pub(super) const BEHIND: [usize; 3] = [1, 10, 100];

/// What one small operation cost, counted from outside the store.
#[derive(Clone, Copy, Debug)]
pub(super) struct Spent {
    pub allocations: u64,
    pub peak: usize,
    pub ops: u64,
    pub blob_ops: u64,
}

/// A 64 B page read and a 64 B commit on one cold reopen.
#[derive(Clone, Copy, Debug)]
pub(super) struct Probe {
    pub read: Spent,
    pub commit: Spent,
}

const OPS: [&str; 8] = [
    "read", "write", "sync", "replace", "truncate", "remove", "list", "stat",
];

fn ops(tally: &MediaTally) -> (u64, u64) {
    let all = OPS.iter().map(|op| tally.total(op)).sum();
    let blobs = OPS.iter().map(|op| tally.count(op, "blobs/segments")).sum();
    (all, blobs)
}

/// Runs `work` on a store whose media `tally` reads, counting all of it.
fn spend(tally: &dyn Fn() -> MediaTally, work: impl FnOnce()) -> Spent {
    let before = tally();
    let (((), allocations), peak) = peak_bytes_during(|| allocations_during(work));
    let (ops, blob_ops) = ops(&tally().since(&before));
    Spent {
        allocations,
        peak,
        ops,
        blob_ops,
    }
}

/// Builds `entities` 64 B pages, each committed with a `shell`-byte
/// spilled shell charged to its record, and returns the probe of a cold
/// reopen behind each of [`BEHIND`] checkpoints.
pub(super) fn probes(name: &str, entities: u64, shell: usize) -> Vec<Probe> {
    let dir = scratch_dir(name);
    let (store, _) = open(files(&dir));
    let mut pages = Vec::new();
    for entity in 0..entities {
        let id = store.blobs().put(&noise(shell, entity)).unwrap();
        let page = store.pages().write(&[entity as u8; 64], &[]).unwrap();
        pages.push(page);
        let charges = BlobCharges::from([(id, shell as u64)]);
        commit(&store, entity.to_le_bytes().repeat(8), charges);
    }
    let root = store.pages().write(b"entities", &pages).unwrap();
    let mut store = Some(store);
    let mut probes = Vec::new();
    for round in 1..=BEHIND[BEHIND.len() - 1] {
        let live = store.take().unwrap();
        commit(&live, vec![round as u8; 64], BlobCharges::new());
        live.checkpoint(&[root], live.last_lsn()).unwrap();
        drop(live);
        if BEHIND.contains(&round) {
            let (probe, reopened) = probe(&dir, pages[0]);
            probes.push(probe);
            store = Some(reopened);
        } else {
            store = Some(open(files(&dir)).0);
        }
    }
    probes
}

/// A cold reopen of `dir`, then one 64 B page read and one 64 B commit.
fn probe(dir: &Path, page: PageRef) -> (Probe, Store) {
    let media = TalliedMedia::new(files(dir));
    let tally = media.tally();
    let (store, _) = open(media);
    let mut bytes = None;
    let read = spend(&tally, || bytes = Some(store.pages().read(page).unwrap()));
    assert_eq!(&*bytes.unwrap(), &[0; 64], "the entity's page reads back");
    let commit = spend(&tally, || {
        super::commit(&store, vec![0x64; 64], BlobCharges::new());
    });
    (Probe { read, commit }, store)
}

/// `large` against `small`: within 1.1x on every axis, and never the blob
/// store.
pub(super) fn assert_flat(small: &[Probe], large: &[Probe]) {
    let within = |a: u64, b: u64| b * 10 <= a * 11;
    for ((behind, s), l) in BEHIND.iter().zip(small).zip(large) {
        for (what, s, l) in [("read", s.read, l.read), ("commit", s.commit, l.commit)] {
            let at = format!("{what} behind {behind} checkpoints: {s:?} vs {l:?}");
            assert!(within(s.allocations, l.allocations), "allocations, {at}");
            assert!(within(s.peak as u64, l.peak as u64), "peak heap, {at}");
            assert!(within(s.ops, l.ops), "media operations, {at}");
            assert_eq!((s.blob_ops, l.blob_ops), (0, 0), "blob store, {at}");
        }
    }
}

#[test]
fn ten_times_the_spilled_entities_cost_a_small_read_or_commit_nothing() {
    let small = probes("scaling-1x", 10, 256 << 10);
    let large = probes("scaling-10x", 100, 256 << 10);
    assert_flat(&small, &large);
}
