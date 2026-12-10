//! Collection reclaims segment disk: a sealed segment left with nothing
//! live is unlinked, and one mostly dead is compacted, its live frames
//! copied forward, so dead chunk bytes leave the media for good, across
//! reopen and scrubbing.

use worth_store::{BlobId, BlobStore, RamDisk, ReclaimLimits, ReclaimReport, Store, StoreConfig};

use crate::suite::blob_disk::{occurrences, segment_files};
use crate::{config, open_ram, Seed};

pub const CHUNK: usize = 64 << 10;

/// One-chunk batches and 256 KiB segments (three chunk frames each),
/// compacted once a quarter dead.
pub fn small_segments(dead_percent: u8) -> StoreConfig {
    config(1)
        .with_blob_batch_bytes(CHUNK)
        .with_blob_segment_bytes(256 << 10)
        .with_blob_compaction_dead_percent(dead_percent)
}

/// A blob to collect and one to keep, six chunks each.
pub struct Pair {
    pub dead: (BlobId, Vec<u8>),
    pub live: (BlobId, Vec<u8>),
}

/// Uploads the pair with their chunks alternating through the segments
/// (`interleave`) or one after the other, then checkpoints.
pub fn upload_pair(store: &Store, interleave: bool) -> Pair {
    let blobs = store.blobs();
    let (dead, live) = (
        Seed::new(21).bytes(6 * CHUNK),
        Seed::new(22).bytes(6 * CHUNK),
    );
    let (mut a, mut b) = (blobs.writer().unwrap(), blobs.writer().unwrap());
    if interleave {
        for (x, y) in dead.chunks(CHUNK).zip(live.chunks(CHUNK)) {
            a.push(x).unwrap();
            b.push(y).unwrap();
        }
    } else {
        a.push(&dead).unwrap();
        b.push(&live).unwrap();
    }
    let pair = Pair {
        dead: (a.commit().unwrap(), dead),
        live: (b.commit().unwrap(), live),
    };
    store.checkpoint(&[], store.last_lsn()).unwrap();
    pair
}

/// Collects everything but `live` until a pass changes nothing.
pub fn collect_until_settled(blobs: &BlobStore, live: BlobId) -> Vec<ReclaimReport> {
    let mut passes = Vec::new();
    loop {
        let report = blobs
            .reclaim_within_budget(&[live], ReclaimLimits::UNBOUNDED)
            .unwrap();
        passes.push(report);
        if report == ReclaimReport::default() {
            return passes;
        }
        assert!(passes.len() < 20, "collection settles: {passes:?}");
    }
}

/// The kept blob reads back, verifies, and a whole scrub pass finds no rot.
pub fn assert_intact(blobs: &BlobStore, (blob, bytes): &(BlobId, Vec<u8>)) {
    assert_eq!(&blobs.read_all(*blob).unwrap(), bytes);
    assert!(blobs.verify(*blob).unwrap());
    let scrub = blobs.scrub_step(usize::MAX).unwrap();
    assert!(
        scrub.completed_pass && scrub.corrupt_chunks.is_empty(),
        "{scrub:?}"
    );
}

/// How many copies of each 64-byte chunk prefix of `bytes` the disk holds.
fn copies(disk: &RamDisk, bytes: &[u8]) -> Vec<usize> {
    bytes
        .chunks(CHUNK)
        .map(|chunk| occurrences(disk, &chunk[..64]).len())
        .collect()
}

#[test]
fn a_sealed_segment_with_nothing_live_is_unlinked() {
    let disk = RamDisk::new();
    let (store, _) = open_ram(&disk, small_segments(100));
    let pair = upload_pair(&store, false);
    let before = store.blobs().inventory().unwrap();
    let passes = collect_until_settled(store.blobs(), pair.live.0);
    let removed: u64 = passes.iter().map(|pass| pass.segments_removed).sum();
    let compacted: u64 = passes.iter().map(|pass| pass.segments_compacted).sum();
    assert_eq!((removed, compacted), (2, 0), "{passes:?}");
    let after = store.blobs().inventory().unwrap();
    assert_eq!(after.segments, before.segments - 2);
    assert_eq!(segment_files(&disk).len() as u64, after.segments);
    assert_eq!(
        copies(&disk, &pair.dead.1),
        [0; 6],
        "dead bytes left the media"
    );
    assert!(after.segment_bytes <= before.segment_bytes - 6 * CHUNK as u64);
    drop(store);
    disk.crash();
    let (store, _) = open_ram(&disk, small_segments(100));
    assert!(!store.blobs().contains(pair.dead.0).unwrap());
    assert_eq!(store.blobs().inventory().unwrap(), after);
    assert_intact(store.blobs(), &pair.live);
}

#[test]
fn a_mostly_dead_segment_is_compacted_and_its_dead_bytes_reclaimed() {
    let disk = RamDisk::new();
    let (store, _) = open_ram(&disk, small_segments(25));
    let pair = upload_pair(&store, true);
    let before = store.blobs().inventory().unwrap();
    let passes = collect_until_settled(store.blobs(), pair.live.0);
    let compacted: u64 = passes.iter().map(|pass| pass.segments_compacted).sum();
    assert!(compacted >= 3, "every mixed sealed segment: {passes:?}");
    let after = store.blobs().inventory().unwrap();
    assert_eq!((after.blobs, after.chunks), (1, 6));
    assert_eq!(
        copies(&disk, &pair.dead.1),
        [0; 6],
        "dead bytes left the media"
    );
    assert_eq!(copies(&disk, &pair.live.1), [1; 6], "live bytes kept once");
    assert!(
        after.segment_bytes < before.segment_bytes - 5 * CHUNK as u64,
        "{before:?} -> {after:?}"
    );
    assert_intact(store.blobs(), &pair.live);
    drop(store);
    disk.crash();
    let (store, _) = open_ram(&disk, small_segments(25));
    assert!(!store.blobs().contains(pair.dead.0).unwrap());
    assert_eq!(store.blobs().inventory().unwrap(), after);
    assert_intact(store.blobs(), &pair.live);
}

#[test]
fn a_segment_under_the_threshold_is_left_alone() {
    let disk = RamDisk::new();
    let (store, _) = open_ram(&disk, small_segments(100));
    let pair = upload_pair(&store, true);
    let passes = collect_until_settled(store.blobs(), pair.live.0);
    let compacted: u64 = passes.iter().map(|pass| pass.segments_compacted).sum();
    assert_eq!(compacted, 0);
    let inventory = store.blobs().inventory().unwrap();
    assert!(inventory.dead_bytes >= 5 * CHUNK as u64, "{inventory:?}");
    assert_intact(store.blobs(), &pair.live);
}
