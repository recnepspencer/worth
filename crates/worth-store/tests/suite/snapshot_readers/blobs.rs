//! Blob segments a snapshot reads survive collection and compaction.

use std::path::Path;

use worth_store::{BlobId, Durability::StrictFullSync, Error, ReclaimLimits};
use worth_store::{FsMedia, SnapshotDirectory, Store};

use super::small_blobs;
use crate::suite::blob_segment_compaction::{upload_pair, CHUNK};
use crate::{scratch_dir, Seed};

fn snapshot(dir: &Path) -> Store {
    let directory = SnapshotDirectory::open(dir).unwrap();
    Store::open_snapshot(directory, small_blobs(), |_, _, _| Ok::<_, Error>(()))
        .unwrap()
        .0
}

/// A record for the next snapshot to open on.
fn committed(store: &Store) {
    drop(store.commit(b"record", StrictFullSync, ()).unwrap());
}

fn segments(dir: &Path) -> usize {
    std::fs::read_dir(dir.join("blobs/segments"))
        .unwrap()
        .filter(|entry| {
            let name = entry.as_ref().unwrap().path();
            name.extension().is_some_and(|extension| extension == "seg")
        })
        .count()
}

/// Checkpoints and collects, answering how many segments were unlinked.
fn collect(store: &Store, live: &[BlobId]) -> u64 {
    store.checkpoint(&[], store.last_lsn()).unwrap();
    committed(store);
    (0..4)
        .map(|_| {
            let limits = ReclaimLimits::UNBOUNDED;
            let report = store.blobs().reclaim_within_budget(live, limits).unwrap();
            report.segments_removed
        })
        .sum()
}

#[test]
fn a_collected_or_compacted_segment_stays_until_its_last_snapshot_leaves() {
    for interleave in [false, true] {
        let dir = scratch_dir("snapshot-blobs");
        let open = || Store::open(FsMedia::open(&dir).unwrap(), small_blobs()).unwrap();
        let (writer, _) = open();
        let pair = upload_pair(&writer, interleave);
        committed(&writer);
        let held = snapshot(&dir);
        let before = segments(&dir);
        assert_eq!(collect(&writer, &[pair.live.0]), 0);
        assert!(!writer.blobs().contains(pair.dead.0).unwrap());
        // A reader of the current revision reads the moved frames.
        let current = snapshot(&dir);
        drop(writer);
        let (writer, _) = open();
        assert_eq!(collect(&writer, &[pair.live.0]), 0);
        for (reader, blob) in [
            (&held, &pair.dead),
            (&held, &pair.live),
            (&current, &pair.live),
        ] {
            assert_eq!(reader.blobs().read_all(blob.0).unwrap(), blob.1);
        }
        drop(held);
        drop(current);
        assert!(collect(&writer, &[pair.live.0]) > 0);
        assert!(segments(&dir) < before);
        assert_eq!(writer.blobs().read_all(pair.live.0).unwrap(), pair.live.1);
    }
}

#[test]
fn a_snapshot_taken_before_the_first_checkpoint_keeps_its_blobs() {
    let dir = scratch_dir("snapshot-first-checkpoint");
    let (writer, _) = Store::open(FsMedia::open(&dir).unwrap(), small_blobs()).unwrap();
    let dropped = Seed::new(31).bytes(6 * CHUNK);
    let id = writer.blobs().put(&dropped).unwrap();
    writer.blobs().put(&Seed::new(32).bytes(6 * CHUNK)).unwrap();
    committed(&writer);
    let held = snapshot(&dir);
    assert_eq!(collect(&writer, &[]), 0);
    assert_eq!(held.blobs().read_all(id).unwrap(), dropped);
    drop(held);
    assert!(collect(&writer, &[]) > 0);
}
