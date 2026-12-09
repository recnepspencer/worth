//! Resumable staging leases: aborts, concurrent identical uploads, reaping.

use std::io::Write;
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::JoinHandle;
use std::time::Duration;

use worth_store::{BlobStore, Error, LeaseId, Media, RamDisk, RamMedia, ReclaimLimits, Store};

use crate::{config, open_ram, Landing, ScriptedMedia, Seed};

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

/// A writer whose lease was aborted (here after its only chunk was stored)
/// cannot commit: the abort already released what the lease protected.
#[test]
fn a_writer_whose_lease_was_aborted_cannot_commit() {
    let disk = RamDisk::new();
    let (store, _) = open_ram(&disk, config(1));
    let blobs = store.blobs();
    let mut writer = blobs.writer().unwrap();
    writer.push(&Seed::new(12).bytes(64 << 10)).unwrap();
    blobs.abort_staged(writer.lease()).unwrap();
    let refused = writer.commit();
    assert!(
        matches!(refused, Err(Error::LeaseMissing { .. })),
        "{refused:?}"
    );
    let listed = RamMedia::new(&disk).list("blobs/objects").unwrap();
    assert!(
        listed.is_empty(),
        "no object record was written: {listed:?}"
    );
}

/// Runs `pass` on another thread the moment a commit is about to write its
/// object record (or has written it), giving that thread time to run before
/// the commit goes on; the handle is collected once the commit returns.
fn racing_the_object_record(
    landing: Landing,
    pass: impl Fn() + Send + Sync + 'static,
) -> (
    ScriptedMedia<RamMedia>,
    RamDisk,
    Arc<Mutex<Option<JoinHandle<()>>>>,
) {
    let disk = RamDisk::new();
    let racer: Arc<Mutex<Option<JoinHandle<()>>>> = Arc::default();
    let spawned = racer.clone();
    let pass = Arc::new(pass);
    let media = ScriptedMedia::new(RamMedia::new(&disk)).with_hook(move |_, name, at| {
        if at == landing && name.starts_with("blobs/objects/") {
            let pass = pass.clone();
            *spawned.lock().unwrap() = Some(std::thread::spawn(move || pass()));
            std::thread::sleep(Duration::from_millis(100));
        }
        Ok(())
    });
    (media, disk, racer)
}

/// A collection pass on another thread, started the moment a commit's
/// object record lands (before the commit returns), treats the blob as
/// young, not garbage.
#[test]
fn a_collection_pass_during_a_commit_keeps_the_committed_blob() {
    let blobs: Arc<OnceLock<BlobStore>> = Arc::default();
    let swept = Arc::new(Mutex::new(Vec::new()));
    let (collector, sweeps) = (blobs.clone(), swept.clone());
    let (media, _disk, racer) = racing_the_object_record(Landing::After, move || {
        let report = collector
            .get()
            .unwrap()
            .reclaim_within_budget(&[], ReclaimLimits::UNBOUNDED)
            .unwrap();
        sweeps.lock().unwrap().push(report);
    });
    let (store, _) = Store::open(media, config(1)).unwrap();
    blobs.set(store.blobs().clone()).ok().unwrap();
    let bytes = Seed::new(13).bytes(100_000);
    let blob = store.blobs().put(&bytes).unwrap();
    racer.lock().unwrap().take().unwrap().join().unwrap();
    let swept = swept.lock().unwrap();
    assert_eq!(swept.len(), 1, "the pass ran during the commit");
    assert_eq!(swept[0].objects_removed, 0, "{:?}", swept[0]);
    assert_eq!(swept[0].chunks_removed, 0, "{:?}", swept[0]);
    assert_eq!(store.blobs().read_all(blob).unwrap(), bytes);
    assert!(store.blobs().verify(blob).unwrap());
}

/// An abort of the committing writer's lease, then a collection pass, on
/// another thread just before the commit writes its object record: the
/// commit has already claimed the lease, so the chunks stay with the blob
/// and the abort finds no lease.
#[test]
fn an_abort_and_collection_pass_during_a_commit_keep_its_chunks() {
    let blobs: Arc<OnceLock<BlobStore>> = Arc::default();
    let lease: Arc<OnceLock<LeaseId>> = Arc::default();
    let aborted = Arc::new(Mutex::new(None));
    let (collector, target, outcome) = (blobs.clone(), lease.clone(), aborted.clone());
    let (media, _disk, racer) = racing_the_object_record(Landing::Before, move || {
        let blobs = collector.get().unwrap();
        *outcome.lock().unwrap() = Some(blobs.abort_staged(*target.get().unwrap()));
        blobs
            .reclaim_within_budget(&[], ReclaimLimits::UNBOUNDED)
            .unwrap();
    });
    let (store, _) = Store::open(media, config(1)).unwrap();
    blobs.set(store.blobs().clone()).ok().unwrap();
    let bytes = Seed::new(16).bytes(100_000);
    let mut writer = store.blobs().writer().unwrap();
    lease.set(writer.lease()).unwrap();
    writer.write_all(&bytes).unwrap();
    let blob = writer.commit().unwrap();
    racer.lock().unwrap().take().unwrap().join().unwrap();
    let aborted = aborted.lock().unwrap().take().unwrap();
    assert!(
        matches!(aborted, Err(Error::LeaseMissing { .. })),
        "{aborted:?}"
    );
    assert_eq!(store.blobs().read_all(blob).unwrap(), bytes);
    assert!(store.blobs().verify(blob).unwrap());
}

/// A lease aborted while its writer stores a chunk stays aborted: the
/// writer refuses the chunk instead of writing the lease record back.
#[test]
fn a_lease_aborted_while_a_chunk_is_stored_is_not_written_back() {
    let disk = RamDisk::new();
    let blobs: Arc<OnceLock<BlobStore>> = Arc::default();
    let lease: Arc<OnceLock<LeaseId>> = Arc::default();
    let (aborter, target) = (blobs.clone(), lease.clone());
    let media = ScriptedMedia::new(RamMedia::new(&disk)).with_hook(move |_, name, landing| {
        if landing == Landing::After
            && name.starts_with("blobs/chunks/")
            && let Some(lease) = target.get()
        {
            aborter.get().unwrap().abort_staged(*lease)?;
        }
        Ok(())
    });
    let (store, _) = Store::open(media, config(1)).unwrap();
    blobs.set(store.blobs().clone()).ok().unwrap();
    let mut writer = store.blobs().writer().unwrap();
    lease.set(writer.lease()).unwrap();
    let refused = writer.push(&Seed::new(17).bytes(64 << 10));
    assert!(
        matches!(refused, Err(Error::LeaseMissing { .. })),
        "{refused:?}"
    );
    assert!(store.blobs().staged_leases().is_empty());
    let listed = RamMedia::new(&disk).list("blobs/leases").unwrap();
    assert!(listed.is_empty(), "no lease record came back: {listed:?}");
}

/// A resume that fails to read a staged chunk leaves the lease resumable
/// (and abortable) instead of attached to a writer that never existed.
#[test]
fn a_resume_that_cannot_read_its_chunks_leaves_the_lease_resumable() {
    let disk = RamDisk::new();
    let (store, _) = open_ram(&disk, config(1));
    let lease = {
        let mut writer = store.blobs().writer().unwrap();
        writer.push(&Seed::new(14).bytes(64 << 10)).unwrap();
        writer.lease()
    };
    let media = RamMedia::new(&disk);
    let bucket = media.list("blobs/chunks").unwrap().remove(0);
    let chunk = media
        .list(&format!("blobs/chunks/{bucket}"))
        .unwrap()
        .remove(0);
    assert!(disk.corrupt(&format!("blobs/chunks/{bucket}/{chunk}"), 0, &[0xff; 8]));
    assert!(store.blobs().resume(lease).is_err());
    assert_eq!(store.blobs().staged_leases(), [lease]);
    store.blobs().abort_staged(lease).unwrap();
}

/// The largest lease lifetime keeps leases across reopens instead of
/// overflowing the epoch arithmetic.
#[test]
fn the_largest_lease_lifetime_keeps_leases_across_reopens() {
    let disk = RamDisk::new();
    let forever = config(1).with_lease_ttl_epochs(u32::MAX);
    {
        let (store, _) = open_ram(&disk, forever.clone());
        let mut writer = store.blobs().writer().unwrap();
        writer.push(&Seed::new(15).bytes(70_000)).unwrap();
    }
    let (store, _) = open_ram(&disk, forever);
    assert_eq!(store.blobs().staged_leases().len(), 1);
}
