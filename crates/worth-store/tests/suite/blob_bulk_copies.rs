//! A bulk copy recreates verified blobs in another store as a few appended
//! runs, syncs each segment it reached once, and survives power loss as a
//! whole once it returns. A blob that fails verification refuses the copy
//! and unindexes every blob it had already placed; copying nothing writes
//! nothing.

use worth_store::{BlobId, Error, RamDisk, Store};

use crate::suite::blob_disk::{locate, segment_files};
use crate::{config, open_ram, Seed};

/// A blob of three chunks.
const BLOB_BYTES: usize = 150_000;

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
fn a_bulk_copy_refused_by_a_rotted_chunk_unindexes_every_blob_it_placed() {
    let (source, from, blobs) = filled(40);
    // Past the first 4 MiB batch, so the copy has placed blobs already.
    let rotted = blobs.get(35).unwrap();
    let (segment, at) = locate(&source, rotted.1.get(..64).unwrap());
    assert!(source.corrupt(&segment, at + 100, b"rot"));
    let to = destination(&RamDisk::new());
    let before = to.media_counters();
    let refused = from
        .blobs()
        .copy_blobs(blobs.iter().map(|(id, _)| *id), to.blobs());
    assert!(
        matches!(refused, Err(Error::ChunkCorrupt { .. })),
        "{refused:?}"
    );
    assert!(to.media_counters().since(&before).writes > 0);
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
fn copying_no_blobs_writes_nothing() {
    let (_, from, _) = filled(1);
    let to = destination(&RamDisk::new());
    let before = to.media_counters();
    from.blobs().copy_blobs([], to.blobs()).unwrap();
    assert_eq!(to.media_counters(), before);
}
