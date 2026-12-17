//! What chunking costs. A small commit made after chunked commits costs
//! exactly what it costs on a store that never chunked: the same heap
//! allocations and the same single-frame media operations. A chunked
//! commit handed over owned streams from the record itself, so its peak
//! heap stays within 1.3x its payload counting the payload, and recovering
//! it within about 2x. A 300-part assembly, one wide record charging 300
//! spilled meshes, lands under one LSN and survives a cold reopen and a
//! checkpoint with every mesh. Every gate runs on `FsMedia`: a `RamDisk`
//! keeps its files on this thread's heap, so their growth would count as
//! the store's. [`scaling`] holds the 1x vs 10x gates and [`cost`] the
//! 2 GiB release run.

mod cost;
mod scaling;

use store_perf_court::{allocations_during, peak_bytes_during, MediaTally, TalliedMedia};
use worth_store::{BlobCharges, BlobId, FsMedia, MediaCounterSnapshot, PendingCommit, Store};

use crate::{config, scratch_dir};

const MIB: usize = 1 << 20;
/// The commit ceiling these stores admit, past the 16 MiB default.
const CEILING: u64 = 64 << 20;

/// A store admitting commits up to [`CEILING`] on `media`.
fn open(media: impl worth_store::Media + 'static) -> (Store, worth_store::Recovery) {
    Store::open(media, config().with_max_commit_bytes(CEILING)).unwrap()
}

/// The files of the store at `dir`.
fn files(dir: &std::path::Path) -> FsMedia {
    FsMedia::open(dir).unwrap()
}

/// `len` bytes no compressor shrinks, distinct per `seed`.
fn noise(len: usize, seed: u64) -> Vec<u8> {
    let mut state = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    (0..len)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state as u8
        })
        .collect()
}

/// One owned commit of `record` charging `blobs`, as a home's cut hands it
/// over: the store's allocations, assignment and flush together. The batch
/// is built first, so the count is the store's alone, like the borrowed
/// slice the single-frame path took.
fn commit(store: &Store, record: Vec<u8>, blobs: BlobCharges) -> u64 {
    let charges = if blobs.is_empty() {
        vec![]
    } else {
        vec![blobs]
    };
    let batch = vec![record];
    let (durable, allocations) = allocations_during(|| {
        let pending: PendingCommit<()> = store
            .assign_owned_with_blobs(batch, &charges, false)
            .unwrap();
        store.make_durable(pending)
    });
    durable.unwrap();
    allocations
}

/// The WAL frames the store `name` left, by kind byte: 1 a single-frame
/// record, 3, 4 and 5 a chunked commit's begin, continuation and end.
fn frames(name: &str) -> std::collections::BTreeMap<u8, u64> {
    const SEGMENT_HEADER: usize = 40;
    const FRAME_HEADER: usize = 24;
    let wal = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("store-perf-court")
        .join(name)
        .join("wal");
    let mut segments: Vec<_> = std::fs::read_dir(wal)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    segments.sort();
    let mut kinds = std::collections::BTreeMap::new();
    for bytes in segments.iter().map(|path| std::fs::read(path).unwrap()) {
        let mut at = SEGMENT_HEADER;
        while let Some(header) = bytes.get(at..at + FRAME_HEADER) {
            let len = u32::from_le_bytes(header[..4].try_into().unwrap()) as usize;
            if len == 0 || at + FRAME_HEADER + len > bytes.len() {
                break;
            }
            *kinds.entry(header[20]).or_insert(0) += 1;
            at += FRAME_HEADER + len;
        }
    }
    kinds
}

/// The allocations and media of `ROUNDS` 1 KiB commits after `warm`.
fn small_commits(
    name: &str,
    warm: impl FnOnce(&Store),
) -> (Vec<u64>, MediaCounterSnapshot, MediaTally) {
    const ROUNDS: usize = 32;
    let media = TalliedMedia::new(files(&scratch_dir(name)));
    let tally = media.tally();
    let (store, _) = open(media);
    for round in 0..8 {
        commit(&store, vec![round; 1 << 10], BlobCharges::new());
    }
    warm(&store);
    for round in 0..8 {
        commit(&store, vec![round; 1 << 10], BlobCharges::new());
    }
    let (counters, ops) = (store.media_counters(), tally());
    let costs = (0..ROUNDS)
        .map(|round| commit(&store, vec![round as u8; 1 << 10], BlobCharges::new()))
        .collect();
    (
        costs,
        store.media_counters().since(&counters),
        tally().since(&ops),
    )
}

#[test]
fn a_small_commit_after_chunked_commits_costs_what_it_costs_where_nothing_chunked() {
    let (plain, plain_media, plain_ops) = small_commits("small-plain", |_| {});
    let (after, after_media, after_ops) = small_commits("small-after-chunks", |store| {
        for seed in 0..2 {
            commit(store, noise(28 * MIB, seed), BlobCharges::new());
        }
    });
    assert_eq!(after, plain, "1 KiB commits allocate as if nothing chunked");
    assert_eq!(
        after_media, plain_media,
        "and write the single-frame layout"
    );
    assert_eq!(after_ops, plain_ops, "op for op, artifact class for class");
    assert_eq!(after_ops.count("write", "wal"), 32, "one append per commit");
    assert_eq!(after_ops.count("sync", "wal"), 32, "one sync per commit");
    assert_eq!(after_ops.total("read"), 0, "a commit reads nothing");
    let (plain_frames, after_frames) = (frames("small-plain"), frames("small-after-chunks"));
    println!("WAL frames by kind: plain {plain_frames:?}, after chunks {after_frames:?}");
    assert_eq!(plain_frames, [(1, 48)].into(), "48 single-frame records");
    // Each 28 MiB commit is a begin, five continuations and an end of 4 MiB.
    let chunked = [(1, 48), (3, 2), (4, 10), (5, 2)].into();
    assert_eq!(after_frames, chunked, "two chunked commits among them");
    // Pinned to the same 32 commits measured on the single-frame store this
    // milestone started from (e403e50b4d^), not to this store's own run.
    assert_eq!(plain, vec![SINGLE_FRAME_ALLOCATIONS; 32]);
    assert_eq!(plain_media, SINGLE_FRAME_MEDIA);
    assert_eq!(format!("{plain_ops:?}"), SINGLE_FRAME_OPS);
}

/// Heap allocations of one 1 KiB commit before chunking existed.
// Windows FsMedia also allocates for UTF-16 paths and file operations.
#[cfg(windows)]
const SINGLE_FRAME_ALLOCATIONS: u64 = 72;
#[cfg(not(windows))]
const SINGLE_FRAME_ALLOCATIONS: u64 = 7;
/// The media of 32 such commits: one 1133 B WAL append, one sync and one
/// manifest replace each.
const SINGLE_FRAME_MEDIA: MediaCounterSnapshot = MediaCounterSnapshot {
    reads: 0,
    read_bytes: 0,
    writes: 32,
    write_bytes: 32 * 1133,
    full_syncs: 32,
    barrier_syncs: 0,
    namespace_syncs: 32,
    atomic_replaces: 32,
    truncations: 0,
    removals: 0,
};
/// The same 32 commits, op by op and artifact class by class.
const SINGLE_FRAME_OPS: &str =
    r#"MediaTally({("replace", "manifest"): 32, ("sync", "wal"): 32, ("write", "wal"): 32})"#;

#[test]
fn streaming_an_owned_chunked_commit_peaks_within_three_tenths_of_its_payload() {
    let mut peaks = Vec::new();
    for len in [20 * MIB, 28 * MIB, 40 * MIB] {
        let (store, _) = open(files(&scratch_dir(&format!("streaming-{len}"))));
        let record = noise(len, len as u64);
        let ((), peak) = peak_bytes_during(|| {
            commit(&store, record, BlobCharges::new());
        });
        assert!(
            len + peak <= len * 13 / 10,
            "{} MiB held {peak} B more while streaming",
            len / MIB
        );
        peaks.push(peak);
    }
    // One frame's scratch, whatever the record's length: no tail copy.
    assert!(peaks.iter().all(|&peak| peak == peaks[0]), "{peaks:?}");
    assert!(peaks[0] <= 4 * MIB + (4 << 10), "{peaks:?}");
}

#[test]
fn recovering_a_chunked_commit_peaks_within_about_twice_its_payload() {
    for len in [20 * MIB, 40 * MIB] {
        let dir = scratch_dir(&format!("recovery-{len}"));
        let record = noise(len, 7);
        {
            let (store, _) = open(files(&dir));
            commit(&store, record.clone(), BlobCharges::new());
        }
        let ((store, recovery), peak) = peak_bytes_during(|| open(files(&dir)));
        assert!(
            peak <= 2 * len + MIB,
            "{} MiB recovery held {peak} B",
            len / MIB
        );
        assert_eq!(recovery.records().len(), 1);
        assert_eq!(recovery.records()[0].payload(), record.as_slice());
        drop(store);
    }
}

/// 300 parts in one record: per part a 70 KiB metadata slice, over 20 MiB
/// in all, and a 24 KiB mesh past the 16 KiB spill threshold, staged in the
/// blob store and charged to the record.
fn assembly(store: &Store) -> (Vec<u8>, Vec<(BlobId, Vec<u8>)>) {
    let meshes: Vec<(BlobId, Vec<u8>)> = (0..300)
        .map(|part| {
            let mesh = noise(24 << 10, 1_000 + part);
            (store.blobs().put(&mesh).unwrap(), mesh)
        })
        .collect();
    let record = (0..300).flat_map(|part| noise(70 << 10, part)).collect();
    (record, meshes)
}

#[test]
fn a_300_part_assembly_lands_under_one_lsn_and_survives_reopen_and_checkpoint() {
    let dir = scratch_dir("assembly");
    let (record, meshes) = {
        let (store, _) = open(files(&dir));
        commit(&store, b"seed".to_vec(), BlobCharges::new());
        let before = store.last_lsn();
        let (record, meshes) = assembly(&store);
        let charges: BlobCharges = meshes.iter().map(|(id, m)| (*id, m.len() as u64)).collect();
        let len = record.len();
        assert!(len > 20 * MIB, "a wide, tall record: {len} B");
        let owned = record.clone();
        let (_, peak) = peak_bytes_during(|| commit(&store, owned, charges));
        assert!(len + peak <= len * 13 / 10, "the commit held {peak} B more");
        assert_eq!(store.last_lsn().get(), before.get() + 1, "one LSN");
        (record, meshes)
    };
    let ((store, recovery), peak) = peak_bytes_during(|| open(files(&dir)));
    assert!(peak <= 2 * record.len() + MIB, "recovery held {peak} B");
    let records = recovery.records();
    assert_eq!(records.last().unwrap().payload(), record.as_slice());
    let root = store.pages().write(b"assembly", &[]).unwrap();
    store.checkpoint(&[root], store.last_lsn()).unwrap();
    let live: Vec<BlobId> = meshes.iter().map(|(id, _)| *id).collect();
    let reclaim = worth_store::ReclaimLimits::UNBOUNDED;
    let swept = store.blobs().reclaim_within_budget(&live, reclaim).unwrap();
    assert_eq!(swept.objects_removed, 0, "every charged mesh stays live");
    drop(store);
    let (store, recovery) = open(files(&dir));
    assert!(
        recovery.records().is_empty(),
        "the checkpoint retired the log"
    );
    for (id, mesh) in &meshes {
        assert_eq!(&store.blobs().read_all(*id).unwrap(), mesh);
    }
}
