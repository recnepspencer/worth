//! A bulk copy recreates verified blobs in another store as a few appended
//! runs, syncs each segment it reached once, and survives power loss as a
//! whole once it returns. Until every blob verified it frames no object,
//! so a refused copy leaves no blob behind, not even after another write
//! syncs its chunks and the power fails; one whose sync fails unindexes
//! what it framed. A collection meanwhile keeps every chunk the copy
//! appended, and a blob the destination already stores keeps its entry,
//! unless its object frame no longer reads back as the copied bytes.
//! Copying nothing writes nothing.

use worth_store::{BlobId, Error, MediaOp, RamDisk, RamMedia, ReclaimLimits, Store};

use crate::suite::blob_disk::{is_segment, locate, object_frame, rewrite_record, segment_files};
use crate::{config, open_ram, ScriptedMedia, Seed};

/// A blob of three chunks: two whole ones and a short tail.
const BLOB_BYTES: usize = 150_000;
/// The smallest batch: every whole chunk appends on its own.
const CHUNK_BATCH: usize = 64 << 10;

/// A store holding `count` distinct blobs, and their bytes.
fn filled(count: u64) -> (RamDisk, Store, Vec<(BlobId, Vec<u8>)>) {
    let disk = RamDisk::new();
    let (store, _) = open_ram(&disk, config(1));
    let blobs = (0..count)
        .map(|at| {
            let bytes = Seed::new(at).bytes(BLOB_BYTES);
            (store.blobs().put(&bytes).unwrap(), bytes)
        })
        .collect();
    (disk, store, blobs)
}

/// A destination whose segments hold 1 MiB, so a copy reaches several.
fn destination(disk: &RamDisk) -> Store {
    open_ram(disk, config(2).with_blob_segment_bytes(1 << 20)).0
}

/// A destination that appends every chunk on its own, rolls its segments
/// at 128 KiB and compacts a sealed segment holding any dead byte.
fn compacting(disk: &RamDisk) -> Store {
    let config = config(2)
        .with_blob_batch_bytes(CHUNK_BATCH)
        .with_blob_segment_bytes(128 << 10)
        .with_blob_compaction_dead_percent(0);
    open_ram(disk, config).0
}

/// Rots the first chunk of `bytes` where `disk` stores it.
fn rot(disk: &RamDisk, bytes: &[u8]) {
    let (segment, at) = locate(disk, bytes.get(..64).unwrap());
    assert!(disk.corrupt(&segment, at + 100, b"rot"));
}

/// One unbounded collection and compaction pass keeping only `live`.
fn collect(store: &Store, live: &[BlobId]) {
    let limits = ReclaimLimits::new(u64::MAX, u64::MAX);
    store.blobs().reclaim_within_budget(live, limits).unwrap();
}

#[test]
fn a_bulk_copy_survives_power_loss_once_it_returns_and_syncs_each_segment_once() {
    let (_, from, blobs) = filled(40);
    let disk = RamDisk::new();
    let to = destination(&disk);
    let before = to.media_counters();
    let ids = blobs.iter().map(|(id, _)| *id);
    from.blobs().copy_blobs(ids, to.blobs()).unwrap();
    let copied = to.media_counters().since(&before);
    // One commit per blob would be 40 appends and 40 syncs.
    let segments = u64::try_from(segment_files(&disk).len()).unwrap();
    assert!(segments > 1, "{segments}");
    assert!(copied.writes <= 2 * segments, "{copied:?}");
    assert!(copied.file_syncs() <= segments, "{copied:?}");
    drop(to);
    disk.crash();
    let to = destination(&disk);
    for (id, bytes) in &blobs {
        assert_eq!(&to.blobs().read_all(*id).unwrap(), bytes);
    }
}

#[test]
fn a_bulk_copy_refused_by_a_rotted_chunk_leaves_no_blob_even_once_another_write_syncs() {
    let (source, from, blobs) = filled(40);
    // Past the first 4 MiB batch, so the copy has appended many blobs' chunks.
    rot(&source, &blobs.get(35).unwrap().1);
    let disk = RamDisk::new();
    // One segment: every frame the copy appended shares the active one.
    let single = || open_ram(&disk, config(2)).0;
    let to = single();
    let before = to.media_counters();
    let (first, _) = blobs.first().unwrap();
    let ids = blobs.iter().enumerate().map(|(at, (id, _))| {
        // No blob is visible while the copy runs.
        if at > 0 {
            assert!(!to.blobs().contains(*first).unwrap(), "visible at {at}");
        }
        *id
    });
    let refused = from.blobs().copy_blobs(ids, to.blobs());
    assert!(
        matches!(refused, Err(Error::ChunkCorrupt { .. })),
        "{refused:?}"
    );
    assert!(to.media_counters().since(&before).writes > 0);
    // An unrelated durable write syncs the segment the copy appended to.
    to.blobs().put(&Seed::new(99).bytes(BLOB_BYTES)).unwrap();
    for (id, _) in &blobs {
        assert!(!to.blobs().contains(*id).unwrap());
    }
    drop(to);
    disk.crash();
    let to = single();
    for (id, _) in &blobs {
        assert!(!to.blobs().contains(*id).unwrap());
    }
    // The destination still takes the copies that verify.
    let (healthy, _) = blobs.split_at(35);
    from.blobs()
        .copy_blobs(healthy.iter().map(|(id, _)| *id), to.blobs())
        .unwrap();
    for (id, bytes) in healthy {
        assert_eq!(&to.blobs().read_all(*id).unwrap(), bytes);
    }
}

#[test]
fn a_bulk_copy_whose_sync_fails_unindexes_its_blobs_and_reopens_without_them() {
    let (_, from, blobs) = filled(4);
    let disk = RamDisk::new();
    let media = ScriptedMedia::new(RamMedia::new(&disk)).failing_once_at_named(
        MediaOp::Sync,
        is_segment,
        1,
    );
    let (to, _) = Store::open(media, config(2)).unwrap();
    let ids = blobs.iter().map(|(id, _)| *id);
    assert!(from.blobs().copy_blobs(ids, to.blobs()).is_err());
    // The failed sync fused the store; its index names none of the blobs.
    assert!(to.blobs().blob_ids().is_empty());
    drop(to);
    disk.crash();
    let to = destination(&disk);
    for (id, _) in &blobs {
        assert!(!to.blobs().contains(*id).unwrap());
    }
}

#[test]
fn a_collection_during_a_bulk_copy_keeps_every_chunk_the_copy_appended() {
    let (_, from, blobs) = filled(3);
    let disk = RamDisk::new();
    let to = compacting(&disk);
    // Before each later blob, a collection that holds nothing live: only
    // the copy's staging lease owes the chunks of the blobs read so far.
    let ids = blobs.iter().enumerate().map(|(at, (id, _))| {
        if at > 0 {
            collect(&to, &[]);
        }
        *id
    });
    from.blobs().copy_blobs(ids, to.blobs()).unwrap();
    drop(to);
    disk.crash();
    let to = compacting(&disk);
    for (id, bytes) in &blobs {
        assert_eq!(&to.blobs().read_all(*id).unwrap(), bytes);
    }
}

#[test]
fn a_blob_the_destination_stores_keeps_its_entry_through_a_refused_copy_and_a_compaction() {
    let (source, from, blobs) = filled(3);
    let [(stored, bytes), (fresh, _), (rotted, rotted_bytes)] = blobs.as_slice() else {
        unreachable!()
    };
    let disk = RamDisk::new();
    let to = compacting(&disk);
    assert_eq!(to.blobs().put(bytes).unwrap(), *stored);
    // A later blob seals the segments the stored one landed in.
    let filler = to.blobs().put(&Seed::new(7).bytes(BLOB_BYTES)).unwrap();
    rot(&source, rotted_bytes);
    // A collection and compaction runs once the fresh blob is read, then
    // the rotted blob refuses the copy.
    let ids = [*stored, *fresh, *rotted].into_iter().inspect(|id| {
        if id == rotted {
            collect(&to, &[*stored, filler]);
        }
    });
    let refused = from.blobs().copy_blobs(ids, to.blobs());
    assert!(
        matches!(refused, Err(Error::ChunkCorrupt { .. })),
        "{refused:?}"
    );
    assert_eq!(&to.blobs().read_all(*stored).unwrap(), bytes);
    assert!(!to.blobs().contains(*fresh).unwrap());
    drop(to);
    disk.crash();
    let to = compacting(&disk);
    assert_eq!(&to.blobs().read_all(*stored).unwrap(), bytes);
}

#[test]
fn copying_blobs_the_destination_stores_durably_writes_nothing_and_keeps_their_entries() {
    let (_, from, blobs) = filled(2);
    let disk = RamDisk::new();
    let to = destination(&disk);
    for (id, bytes) in &blobs {
        assert_eq!(to.blobs().put(bytes).unwrap(), *id);
    }
    let before = to.media_counters();
    let ids = blobs.iter().map(|(id, _)| *id);
    from.blobs().copy_blobs(ids, to.blobs()).unwrap();
    // No second object frame, so no entry a compaction could strand.
    assert_eq!(to.media_counters().since(&before).writes, 0);
    drop(to);
    disk.crash();
    let to = destination(&disk);
    for (id, bytes) in &blobs {
        assert_eq!(&to.blobs().read_all(*id).unwrap(), bytes);
    }
}

/// A destination storing the one blob `from` holds, its bytes and its id.
fn holding_the_same_blob() -> (Store, RamDisk, Store, BlobId) {
    let (_, from, blobs) = filled(1);
    let disk = RamDisk::new();
    let to = destination(&disk);
    let [(id, bytes)] = blobs.as_slice() else {
        unreachable!("one blob")
    };
    assert_eq!(to.blobs().put(bytes).unwrap(), *id);
    (from, disk, to, *id)
}

#[test]
fn copying_a_blob_whose_stored_object_frame_fails_its_checksum_is_refused_as_corrupt() {
    let (from, disk, to, id) = holding_the_same_blob();
    let (segment, _, end) = object_frame(&disk, id);
    let last = disk.contents(&segment).unwrap()[end - 1];
    assert!(disk.corrupt(&segment, end - 1, &[!last]));
    let refused = from.blobs().copy_blobs([id], to.blobs());
    assert!(matches!(refused, Err(Error::Corrupt { .. })), "{refused:?}");
    assert!(
        to.blobs().read_all(id).is_err(),
        "the stored blob is unreadable"
    );
}

#[test]
fn copying_a_blob_whose_stored_object_record_lies_about_its_length_is_refused_as_corrupt() {
    let (from, disk, to, id) = holding_the_same_blob();
    let claimed = u64::try_from(BLOB_BYTES).unwrap() + 1;
    rewrite_record(&disk, id, 0, &claimed.to_le_bytes());
    let before = to.media_counters();
    let refused = from.blobs().copy_blobs([id], to.blobs());
    assert!(matches!(refused, Err(Error::Corrupt { .. })), "{refused:?}");
    // Refused before any sync: nothing the copy appended became durable.
    assert_eq!(to.media_counters().since(&before).file_syncs(), 0);
}

#[test]
fn a_blob_spanning_many_batches_copies_with_one_append_per_batch() {
    let disk = RamDisk::new();
    let (from, _) = open_ram(&RamDisk::new(), config(1));
    let bytes = Seed::new(3).bytes(32 * CHUNK_BATCH);
    let id = from.blobs().put(&bytes).unwrap();
    let batched = || open_ram(&disk, config(2).with_blob_batch_bytes(CHUNK_BATCH)).0;
    let to = batched();
    let before = to.media_counters();
    from.blobs().copy_blobs([id], to.blobs()).unwrap();
    let copied = to.media_counters().since(&before);
    // 32 single-chunk runs, then the object frame; one segment sync.
    assert!(copied.writes <= 33, "{copied:?}");
    assert_eq!(copied.file_syncs(), 1, "{copied:?}");
    drop(to);
    disk.crash();
    assert_eq!(batched().blobs().read_all(id).unwrap(), bytes);
}

#[test]
fn copying_no_blobs_writes_nothing() {
    let (_, from, _) = filled(1);
    let to = destination(&RamDisk::new());
    let before = to.media_counters();
    from.blobs().copy_blobs([], to.blobs()).unwrap();
    assert_eq!(to.media_counters(), before);
}
