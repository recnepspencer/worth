//! Content-addressed blobs: dedupe, seeking reads, collection and scrubbing.

use std::io::{Read, Seek, SeekFrom};

use worth_store::{
    crc32c, BlobId, BlobStore, Error, MediaCounterSnapshot, RamDisk, ReclaimLimits, Store,
};

use crate::suite::blob_disk::{hex, locate, occurrences, sha256};
use crate::{config, open_ram, Seed};

fn put(blobs: &BlobStore, bytes: &[u8]) -> BlobId {
    blobs.put(bytes).unwrap()
}

#[test]
fn identical_blobs_and_chunks_are_stored_once() {
    let disk = RamDisk::new();
    let (store, _) = open_ram(&disk, config(1));
    let bytes = Seed::new(1).bytes(200 << 10);
    let first = put(store.blobs(), &bytes);
    let chunks = store.blobs().inventory().unwrap().chunks;
    assert_eq!(chunks, 4, "200 KiB is four 64 KiB chunks");
    assert_eq!(put(store.blobs(), &bytes), first);
    let mut extended = bytes.clone();
    extended.extend_from_slice(b"tail");
    let second = put(store.blobs(), &extended);
    assert_ne!(second, first);
    let inventory = store.blobs().inventory().unwrap();
    assert_eq!(
        inventory.chunks,
        chunks + 1,
        "only the differing last chunk is new"
    );
    assert_eq!(inventory.blobs, 2);
    assert_eq!(
        inventory.chunk_bytes,
        u64::try_from(bytes.len() + extended.len() % (64 << 10)).unwrap(),
        "every distinct chunk is stored once: the shared three and both last ones"
    );
    // Whole chunks as needles: the two last chunks share a prefix.
    for chunk in extended.chunks(64 << 10) {
        assert_eq!(
            occurrences(&disk, chunk).len(),
            1,
            "each chunk's bytes are on the media once"
        );
    }
    assert_eq!(store.blobs().read_all(first).unwrap(), bytes);
    assert_eq!(store.blobs().read_all(second).unwrap(), extended);
    assert!(store.blobs().staged_leases().is_empty());
}

#[test]
fn blob_readers_seek_and_read_across_chunk_boundaries() {
    let disk = RamDisk::new();
    let (store, _) = open_ram(&disk, config(1));
    let bytes = Seed::new(2).bytes(150_000);
    let mut reader = store.blobs().reader(put(store.blobs(), &bytes)).unwrap();
    assert_eq!(reader.len(), 150_000);
    let mut window = [0; 20];
    reader.seek(SeekFrom::Start(65_530)).unwrap();
    reader.read_exact(&mut window).unwrap();
    assert_eq!(window, bytes[65_530..65_550]);
    reader.seek(SeekFrom::Current(-40)).unwrap();
    reader.read_exact(&mut window).unwrap();
    assert_eq!(window, bytes[65_510..65_530]);
    reader.seek(SeekFrom::End(-5)).unwrap();
    let mut rest = Vec::new();
    reader.read_to_end(&mut rest).unwrap();
    assert_eq!(rest, bytes[149_995..]);
    assert!(
        reader.seek(SeekFrom::Current(-200_000)).is_err(),
        "seeking before the start is refused"
    );
}

/// Overwrites `value` at `field` bytes into the blob's object record and
/// reseals the frame's checksum, so the record stays well-formed but lies.
/// An object frame is a `u32` length, a kind byte, the blob id, the
/// committing lease, then the record (its `u64` length, a `u32` chunk count
/// and the chunk ids), and a CRC32C of everything before it.
fn rewrite_record(disk: &RamDisk, blob: BlobId, field: usize, value: &[u8]) {
    let (segment, at) = locate(disk, &blob.to_bytes());
    let start = at - 5;
    let field = at + 40 + field;
    let mut bytes = disk.contents(&segment).unwrap();
    let declared = u32::from_le_bytes(bytes[start..start + 4].try_into().unwrap()) as usize;
    bytes[field..field + value.len()].copy_from_slice(value);
    let crc = crc32c(&bytes[start..start + 4 + declared]);
    assert!(disk.corrupt(&segment, field, value));
    assert!(disk.corrupt(&segment, start + 4 + declared, &crc.to_le_bytes()));
}

/// The record claims `len` bytes its chunks lack.
fn overstate_length(disk: &RamDisk, blob: BlobId, len: u64) {
    rewrite_record(disk, blob, 0, &len.to_le_bytes());
}

#[test]
fn reading_into_a_chunk_shorter_than_the_object_length_is_corruption_not_the_end() {
    let disk = RamDisk::new();
    let (store, _) = open_ram(&disk, config(1));
    let bytes = Seed::new(3).bytes((64 << 10) + 10);
    let blob = put(store.blobs(), &bytes);
    overstate_length(&disk, blob, 2 * (64 << 10));
    let mut reader = store.blobs().reader(blob).unwrap();
    reader.seek(SeekFrom::Start((64 << 10) + 10)).unwrap();
    let error = reader.read(&mut [0; 8]).expect_err("the chunk ended early");
    let inner = error
        .get_ref()
        .and_then(|inner| inner.downcast_ref::<Error>());
    assert!(
        matches!(inner, Some(Error::Corrupt { offset, .. }) if *offset == (64 << 10) + 10),
        "{error:?}"
    );
    let mut all = Vec::new();
    reader.seek(SeekFrom::Start(0)).unwrap();
    assert!(
        reader.read_to_end(&mut all).is_err(),
        "a truncated blob never reads as a shorter one"
    );
}

#[test]
fn verifying_a_blob_checks_the_whole_object_and_never_writes() {
    let disk = RamDisk::new();
    let (store, _) = open_ram(&disk, config(1));
    let blobs = store.blobs();
    let bytes = [30, 31, 32, 33].map(|seed| Seed::new(seed).bytes(150_000));
    let [short, swapped, intact, rotten] = [0, 1, 2, 3].map(|i| put(blobs, &bytes[i]));
    // Each chunk verifies, but the record claims a length they do not tile.
    overstate_length(&disk, short, 3 * (64 << 10));
    // Each chunk verifies and the length holds, but the second chunk is
    // another blob's: only the whole-blob digest catches it.
    let foreign = sha256(&bytes[2][64 << 10..128 << 10]);
    rewrite_record(&disk, swapped, 12 + 32, &foreign);
    let (segment, at) = locate(&disk, &bytes[3][..64]);
    assert!(disk.corrupt(&segment, at + 100, b"rot"));
    let writes = |counters| MediaCounterSnapshot {
        reads: 0,
        read_bytes: 0,
        ..counters
    };
    let before = writes(store.media_counters());
    let verdicts = [short, swapped, intact, rotten].map(|blob| blobs.verify(blob).unwrap());
    assert_eq!(verdicts, [false, false, true, false]);
    assert_eq!(
        writes(store.media_counters()),
        before,
        "verify is read-only"
    );
    assert_eq!(blobs.inventory().unwrap().quarantined, 0);
    let scrub = blobs.scrub_step(usize::MAX).unwrap();
    let rotten_chunk = hex(&sha256(&bytes[3][..64 << 10]));
    assert_eq!(
        scrub.corrupt_chunks,
        [rotten_chunk],
        "the scrub still finds it"
    );
}

/// A step of no chunks keeps the pass where it was instead of restarting it.
#[test]
fn an_empty_scrub_step_keeps_the_pass_in_place() {
    let disk = RamDisk::new();
    let (store, _) = open_ram(&disk, config(1));
    put(store.blobs(), &Seed::new(18).bytes(150_000));
    let first = store.blobs().scrub_step(1).unwrap();
    let idle = store.blobs().scrub_step(0).unwrap();
    let rest = store.blobs().scrub_step(8).unwrap();
    assert_eq!(
        (
            first.chunks_checked,
            idle.chunks_checked,
            rest.chunks_checked
        ),
        (1, 0, 2)
    );
    assert!(!idle.completed_pass && rest.completed_pass);
}

#[test]
fn scrub_steps_find_bit_rot_and_quarantine_the_chunk() {
    let disk = RamDisk::new();
    let (store, _) = open_ram(&disk, config(1));
    let bytes = Seed::new(3).bytes(150_000);
    let blob = put(store.blobs(), &bytes);
    let second = &bytes[64 << 10..128 << 10];
    let (segment, at) = locate(&disk, &second[..64]);
    assert!(disk.corrupt(&segment, at + 100, b"rot"));
    let mut found = Vec::new();
    let mut checked = 0;
    loop {
        let step = store.blobs().scrub_step(1).unwrap();
        checked += step.chunks_checked;
        found.extend(step.corrupt_chunks);
        if step.completed_pass {
            break;
        }
    }
    assert_eq!(
        (checked, found.len()),
        (3, 1),
        "a pass checks every chunk once and finds the rot"
    );
    assert_eq!(found, [hex(&sha256(second))]);
    let inventory = store.blobs().inventory().unwrap();
    assert_eq!((inventory.chunks, inventory.quarantined), (2, 1));
    assert!(!store.blobs().verify(blob).unwrap());
    assert!(matches!(
        store.blobs().read_all(blob),
        Err(Error::ChunkCorrupt { .. } | Error::BlobMissing { .. })
    ));
}

#[test]
fn collection_removes_only_unreachable_blobs_within_its_limits() {
    let disk = RamDisk::new();
    let (store, _) = open_ram(&disk, config(1));
    let blobs: Vec<BlobId> = (0..4)
        .map(|n| put(store.blobs(), &Seed::new(10 + n).bytes(70_000)))
        .collect();
    store.checkpoint(&[], store.last_lsn()).unwrap();
    let live = [blobs[0]];
    let first = store
        .blobs()
        .reclaim_within_budget(&live, ReclaimLimits::new(1, u64::MAX))
        .unwrap();
    assert_eq!(first.objects_removed + first.chunks_removed, 1);
    assert!(first.more_remaining);
    let rest = store
        .blobs()
        .reclaim_within_budget(&live, ReclaimLimits::UNBOUNDED)
        .unwrap();
    assert!(!rest.more_remaining);
    assert_eq!(first.objects_removed + rest.objects_removed, 3);
    assert_eq!(
        first.chunks_removed + rest.chunks_removed,
        6,
        "two chunks for each dead blob"
    );
    assert_eq!(
        store.blobs().read_all(blobs[0]).unwrap(),
        Seed::new(10).bytes(70_000)
    );
    assert!(!store.blobs().contains(blobs[1]).unwrap());
    assert!(matches!(
        store.blobs().read_all(blobs[1]),
        Err(Error::BlobMissing { .. })
    ));
}

#[test]
fn blobs_stored_since_the_last_checkpoint_survive_collection() {
    let disk = RamDisk::new();
    let (store, _) = open_ram(&disk, config(1));
    let young = put(store.blobs(), b"not yet referenced by any checkpoint");
    let report = store
        .blobs()
        .reclaim_within_budget(&[], ReclaimLimits::UNBOUNDED)
        .unwrap();
    assert_eq!(report.objects_removed, 0);
    assert!(store.blobs().contains(young).unwrap());
    store.checkpoint(&[], store.last_lsn()).unwrap();
    let report = store
        .blobs()
        .reclaim_within_budget(&[], ReclaimLimits::UNBOUNDED)
        .unwrap();
    assert_eq!((report.objects_removed, report.chunks_removed), (1, 1));
    drop::<Store>(store);
}

#[test]
fn admission_reads_verify_blob_chunks_without_quarantining_or_syncing() {
    use std::sync::Arc;
    use worth_store::{Media, RamMedia, StoreSource};

    let disk = RamDisk::new();
    let (store, _) = open_ram(&disk, config(1));
    let good = put(store.blobs(), b"still readable");
    let bytes = Seed::new(8).bytes(2048);
    let damaged = put(store.blobs(), &bytes);
    store.checkpoint(&[], store.last_lsn()).unwrap();
    drop(store);
    let (segment, at) = locate(&disk, &bytes);
    assert!(disk.corrupt(&segment, at, b"rot"));
    let media = Arc::new(RamMedia::new(&disk));
    let observer = media.observer();
    let result = Store::open_admitted(StoreSource::Shared(media), config(1), |reader, _, _| {
        assert!(matches!(
            Store::open(RamMedia::new(&disk), config(1)),
            Err(Error::WriterLocked)
        ));
        assert_eq!(reader.read_blob(good)?, b"still readable");
        reader.read_blob(damaged)
    });
    assert!(matches!(result, Err(Error::ChunkCorrupt { .. })));
    let ops = observer.snapshot();
    assert_eq!(
        (ops.write_bytes, ops.syncs(), ops.removals, ops.truncations),
        (0, 0, 0, 0)
    );

    let (store, _) = open_ram(&disk, config(1));
    assert_eq!(store.epoch().get(), 2);
    assert!(matches!(
        store.blobs().read_all(damaged),
        Err(Error::ChunkCorrupt { .. })
    ));
    assert_eq!(store.blobs().inventory().unwrap().quarantined, 1);
}
