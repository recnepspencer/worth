//! Content-addressed blobs: dedupe, seeking reads, collection and scrubbing.

use std::io::{Read, Seek, SeekFrom};

use worth_store::{
    crc32c, BlobId, BlobStore, Error, Media, RamDisk, RamMedia, ReclaimLimits, Store,
};

use crate::{config, open_ram, Seed};

fn files_under(disk: &RamDisk, dir: &str) -> Vec<String> {
    let media = RamMedia::new(disk);
    let mut found = Vec::new();
    for fanout in media.list(dir).unwrap() {
        for file in media.list(&format!("{dir}/{fanout}")).unwrap() {
            found.push(format!("{dir}/{fanout}/{file}"));
        }
    }
    found
}

fn put(blobs: &BlobStore, bytes: &[u8]) -> BlobId {
    blobs.put(bytes).unwrap()
}

#[test]
fn identical_blobs_and_chunks_are_stored_once() {
    let disk = RamDisk::new();
    let (store, _) = open_ram(&disk, config(1));
    let bytes = Seed::new(1).bytes(200 << 10);
    let first = put(store.blobs(), &bytes);
    let chunks = files_under(&disk, "blobs/chunks").len();
    assert_eq!(chunks, 4, "200 KiB is four 64 KiB chunks");
    assert_eq!(put(store.blobs(), &bytes), first);
    let mut extended = bytes.clone();
    extended.extend_from_slice(b"tail");
    let second = put(store.blobs(), &extended);
    assert_ne!(second, first);
    assert_eq!(
        files_under(&disk, "blobs/chunks").len(),
        chunks + 1,
        "only the differing last chunk is new"
    );
    assert_eq!(files_under(&disk, "blobs/objects").len(), 2);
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

/// Rewrites the object record's recorded length to `len`, resealing its
/// checksum, so the record is well-formed but claims bytes its chunks lack.
fn overstate_length(disk: &RamDisk, object: &str, len: u64) {
    let bytes = disk.contents(object).expect("the object record exists");
    let mut body = bytes[..bytes.len() - 4].to_vec();
    body[8..16].copy_from_slice(&len.to_le_bytes());
    assert!(disk.corrupt(object, 8, &len.to_le_bytes()));
    assert!(disk.corrupt(object, body.len(), &crc32c(&body).to_le_bytes()));
}

#[test]
fn reading_into_a_chunk_shorter_than_the_object_length_is_corruption_not_the_end() {
    let disk = RamDisk::new();
    let (store, _) = open_ram(&disk, config(1));
    let bytes = Seed::new(3).bytes((64 << 10) + 10);
    let blob = put(store.blobs(), &bytes);
    let objects = files_under(&disk, "blobs/objects");
    let [object] = objects.as_slice() else {
        panic!("one object record: {objects:?}");
    };
    overstate_length(&disk, object, 2 * (64 << 10));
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
    let blob = put(store.blobs(), &Seed::new(3).bytes(150_000));
    let chunks = files_under(&disk, "blobs/chunks");
    assert!(disk.corrupt(&chunks[1], 100, b"rot"));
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
    assert!(chunks[1].ends_with(&found[0]));
    assert_eq!(
        files_under(&disk, "blobs/quarantine").len()
            + RamMedia::new(&disk).list("blobs/quarantine").unwrap().len(),
        1
    );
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
