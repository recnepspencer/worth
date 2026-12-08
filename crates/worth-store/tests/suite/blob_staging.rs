//! Resumable staging leases: aborts, concurrent identical uploads, reaping.

use std::io::Write;

use worth_store::{Error, RamDisk, ReclaimLimits};

use crate::{config, open_ram, Seed};

const SHARED: usize = 256 << 10;

/// Writer A aborts, and collection runs, while writer B is still staging
/// the same 256 KiB: B's lease protects the shared chunks, so B commits a
/// bit-exact blob.
#[test]
fn an_abort_racing_an_identical_upload_leaves_the_other_blob_bit_exact() {
    let disk = RamDisk::new();
    let (store, _) = open_ram(&disk, config(1));
    let bytes = Seed::new(4).bytes(SHARED);
    let blobs = store.blobs();
    let (mut a, mut b) = (blobs.writer().unwrap(), blobs.writer().unwrap());
    a.write_all(&bytes).unwrap();
    b.write_all(&bytes[..SHARED / 2]).unwrap();
    a.abort().unwrap();
    store.checkpoint(&[], store.last_lsn()).unwrap();
    let swept = blobs
        .reclaim_within_budget(&[], ReclaimLimits::UNBOUNDED)
        .unwrap();
    assert_eq!(
        swept.chunks_removed, 2,
        "only the chunks no lease holds are collected"
    );
    b.write_all(&bytes[SHARED / 2..]).unwrap();
    let blob = b.commit().unwrap();
    store.checkpoint(&[], store.last_lsn()).unwrap();
    blobs
        .reclaim_within_budget(&[blob], ReclaimLimits::UNBOUNDED)
        .unwrap();
    assert_eq!(blobs.read_all(blob).unwrap(), bytes);
    assert!(blobs.verify(blob).unwrap());
}

#[test]
fn aborting_a_staged_upload_drops_its_lease_but_not_its_chunks() {
    let disk = RamDisk::new();
    let (store, _) = open_ram(&disk, config(1));
    let mut writer = store.blobs().writer().unwrap();
    writer.push(&Seed::new(5).bytes(140_000)).unwrap();
    let lease = writer.lease();
    drop(writer);
    assert_eq!(store.blobs().staged_leases(), [lease]);
    store.blobs().abort_staged(lease).unwrap();
    assert!(store.blobs().staged_leases().is_empty());
    assert!(matches!(
        store.blobs().abort_staged(lease),
        Err(Error::LeaseMissing { .. })
    ));
    let media = worth_store::RamMedia::new(&disk);
    let fanouts = worth_store::Media::list(&media, "blobs/chunks").unwrap();
    let chunks: usize = fanouts
        .iter()
        .map(|dir| {
            worth_store::Media::list(&media, &format!("blobs/chunks/{dir}"))
                .unwrap()
                .len()
        })
        .sum();
    assert_eq!(chunks, 2, "both full chunks are still stored");
}

#[test]
fn a_staged_upload_resumes_after_a_crash_from_its_last_durable_chunk() {
    let disk = RamDisk::new();
    let bytes = Seed::new(6).bytes(300_000);
    let lease = {
        let (store, _) = open_ram(&disk, config(1));
        let mut writer = store.blobs().writer().unwrap();
        writer.push(&bytes[..150_000]).unwrap();
        assert_eq!(writer.durable_len(), 2 * 65_536);
        writer.lease()
    };
    disk.crash();
    let (store, _) = open_ram(&disk, config(1));
    assert_eq!(store.blobs().staged_leases(), [lease]);
    let mut writer = store.blobs().resume(lease).unwrap();
    assert!(
        matches!(store.blobs().resume(lease), Err(Error::LeaseMissing { .. })),
        "one writer per lease"
    );
    let resume_at = writer.durable_len() as usize;
    assert_eq!(resume_at, 2 * 65_536);
    writer.push(&bytes[resume_at..]).unwrap();
    let blob = writer.commit().unwrap();
    assert_eq!(store.blobs().read_all(blob).unwrap(), bytes);
    assert_eq!(
        blob,
        store.blobs().put(&bytes).unwrap(),
        "a resumed blob has its content's id"
    );
}

#[test]
fn staging_leases_older_than_their_ttl_are_reaped_on_reopen() {
    let disk = RamDisk::new();
    let ttl = config(1).with_lease_ttl_epochs(1);
    {
        let (store, _) = open_ram(&disk, ttl.clone());
        let mut writer = store.blobs().writer().unwrap();
        writer.push(&Seed::new(7).bytes(70_000)).unwrap();
    }
    let (store, _) = open_ram(&disk, ttl.clone());
    assert_eq!(
        store.blobs().staged_leases().len(),
        1,
        "one epoch later the lease is still young"
    );
    drop(store);
    let (store, _) = open_ram(&disk, ttl);
    assert!(
        store.blobs().staged_leases().is_empty(),
        "two epochs later it is reaped"
    );
    let swept = store
        .blobs()
        .reclaim_within_budget(&[], ReclaimLimits::UNBOUNDED)
        .unwrap();
    assert_eq!(
        swept.chunks_removed, 1,
        "the reaped lease's chunk is collectable"
    );
}
