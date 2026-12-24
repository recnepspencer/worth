//! Gate 4: a 5,000-operation burst publishes once per strict receipt
//! plus fixed open and checkpoint costs. Each reclaim pass deletes at most
//! its budget with media work that does not grow with what it deletes: a
//! pass drops index entries and persists the segment indexes it changed,
//! and removes files only when a whole segment died.

use store_perf_court::{MediaTally, TalliedMedia};
use worth_store::{BlobId, Durability, RamDisk, RamMedia, ReclaimLimits, Store};

use crate::config;

const PASS_ARTIFACTS: u64 = 64;

struct Burst {
    /// Every operation from the first open through the last reclaim pass.
    whole: MediaTally,
    /// The first reclaim pass alone.
    first_pass: MediaTally,
    passes: usize,
    deleted: u64,
}

/// `ops` operations (every tenth stores a blob, every tenth a strict commit,
/// the rest buffered commits), a checkpoint and close, a reopen, then
/// budgeted reclaim passes that keep every other blob until none is left.
fn burst(ops: usize) -> Burst {
    let disk = RamDisk::new();
    let media = TalliedMedia::new(RamMedia::new(&disk));
    let tally = media.tally();
    let (store, _) = Store::open(media, config().with_segment_bytes(4096)).unwrap();
    let mut blobs: Vec<BlobId> = Vec::new();
    for op in 0..ops {
        match op % 10 {
            0 => blobs.push(
                store
                    .blobs()
                    .put(&(op as u64).to_le_bytes().repeat(16))
                    .unwrap(),
            ),
            9 => {
                store
                    .commit(&op.to_le_bytes(), Durability::StrictFullSync, ())
                    .unwrap()
                    .durable()
                    .unwrap();
            }
            _ => drop(
                store
                    .commit(&op.to_le_bytes(), Durability::MemoryOnly, ())
                    .unwrap(),
            ),
        }
    }
    store.checkpoint(&[], store.last_lsn()).unwrap();
    let before_close = tally();
    drop(store);

    let media = TalliedMedia::new(RamMedia::new(&disk));
    let reopened = media.tally();
    let (store, _) = Store::open(media, config().with_segment_bytes(4096)).unwrap();
    let live: Vec<BlobId> = blobs.iter().step_by(2).copied().collect();
    let limits = ReclaimLimits::new(PASS_ARTIFACTS, u64::MAX);
    let (mut passes, mut deleted, mut first_pass) = (0, 0, None);
    loop {
        let before = reopened();
        let report = store.blobs().reclaim_within_budget(&live, limits).unwrap();
        let spent = reopened().since(&before);
        let removed = report.objects_removed + report.chunks_removed;
        assert!(
            removed <= PASS_ARTIFACTS,
            "a pass deleted {removed} artifacts"
        );
        // Every small blob shares the one active segment: a pass rewrites
        // its index, after syncing it at most once, and unlinks nothing.
        assert_eq!(
            (
                spent.total("remove"),
                spent.total("write"),
                spent.total("replace")
            ),
            (2 * report.segments_removed, 0, 1),
            "{report:?}"
        );
        assert!(spent.total("sync") <= 1, "{report:?}");
        first_pass.get_or_insert(spent);
        passes += 1;
        deleted += removed;
        if !report.more_remaining {
            break;
        }
    }
    for blob in &live {
        assert!(
            store.blobs().contains(*blob).unwrap(),
            "reclaim deleted a live blob"
        );
    }
    Burst {
        whole: before_close.plus(&reopened()),
        first_pass: first_pass.unwrap(),
        passes,
        deleted,
    }
}

#[test]
fn burst_publications_follow_strict_receipts_and_reclaim_stays_within_budget() {
    let small = burst(500);
    let large = burst(5_000);
    // Only open, checkpoint and reopen replace the manifest; strict receipts
    // advance durable_tail in place without manifest atomic_replace churn.
    assert_eq!(small.whole.count("replace", "manifest"), 3);
    assert_eq!(large.whole.count("replace", "manifest"), 3);
    assert_eq!(small.whole.count("write", "durable_tail"), 50);
    assert_eq!(large.whole.count("write", "durable_tail"), 500);
    // Half of 500 blobs is garbage: 250 objects and their 250 chunks.
    assert_eq!(large.deleted, 500);
    assert_eq!(large.passes, 500usize.div_ceil(PASS_ARTIFACTS as usize));
    assert_eq!(
        large.first_pass.total("replace"),
        small.first_pass.total("replace"),
        "a pass of 64 deletions costs what a pass of 50 does"
    );
    assert_eq!(small.deleted, 50);
    assert_eq!(small.passes, 1);
}
