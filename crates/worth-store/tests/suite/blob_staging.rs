//! Resumable staging leases: aborts, concurrent identical uploads, reaping.

use std::io::Write;
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::JoinHandle;
use std::time::Duration;

use worth_store::{
    BlobStore, Error, LeaseId, Media, MediaOp, RamDisk, RamMedia, ReclaimLimits, Store,
};

use crate::suite::blob_disk::locate;
use crate::{config, open_ram, Landing, ScriptedMedia, Seed};

const SHARED: usize = 256 << 10;

/// Writer A aborts, and collection runs, while writer B is still staging
/// the same 256 KiB: B's lease protects the shared chunks both flushed, so
/// B commits a bit-exact blob.
#[test]
fn an_abort_racing_an_identical_upload_leaves_the_other_blob_bit_exact() {
    let disk = RamDisk::new();
    let (store, _) = open_ram(&disk, config(1));
    let bytes = Seed::new(4).bytes(SHARED);
    let blobs = store.blobs();
    let (mut a, mut b) = (blobs.writer().unwrap(), blobs.writer().unwrap());
    a.write_all(&bytes).unwrap();
    a.flush().unwrap();
    b.write_all(&bytes[..SHARED / 2]).unwrap();
    b.flush().unwrap();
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
    assert_eq!(
        store.blobs().inventory().unwrap().chunks,
        2,
        "both full chunks are still stored"
    );
}

#[test]
fn a_staged_upload_resumes_after_a_crash_from_its_last_durable_chunk() {
    let disk = RamDisk::new();
    let bytes = Seed::new(6).bytes(300_000);
    let per_chunk = config(1).with_blob_batch_bytes(64 << 10);
    let lease = {
        let (store, _) = open_ram(&disk, per_chunk.clone());
        let mut writer = store.blobs().writer().unwrap();
        writer.push(&bytes[..150_000]).unwrap();
        assert_eq!(writer.durable_len(), 2 * 65_536);
        writer.lease()
    };
    disk.crash();
    let (store, _) = open_ram(&disk, per_chunk);
    assert_eq!(store.blobs().staged_leases(), [lease]);
    let mut writer = store.blobs().resume(lease).unwrap();
    assert!(
        matches!(store.blobs().resume(lease), Err(Error::LeaseBusy)),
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
    assert!(blobs.blob_ids().is_empty(), "no object record was written");
}

/// Runs `pass` on another thread the moment a commit is about to append
/// its object record (or has appended it), giving that thread time to run
/// before the commit goes on; the handle is collected once the commit
/// returns.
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
    let media = ScriptedMedia::new(RamMedia::new(&disk)).with_hook(move |op, name, at| {
        if op == MediaOp::Append && at == landing && name.starts_with("blobs/segments/") {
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

/// A lease aborted while its writer syncs a batch stays aborted: the
/// writer refuses the batch instead of recording it, and no log returns.
/// The abort runs on another thread the moment the second batch is
/// appended to the log (the writer holds the blob state until then) and
/// wins the state while the slowed sync runs.
#[test]
fn a_lease_aborted_while_its_batch_syncs_is_not_written_back() {
    let disk = RamDisk::new();
    let blobs: Arc<OnceLock<BlobStore>> = Arc::default();
    let lease: Arc<OnceLock<LeaseId>> = Arc::default();
    let racer: Arc<Mutex<Option<JoinHandle<Result<(), Error>>>>> = Arc::default();
    let (aborter, target, spawned) = (blobs.clone(), lease.clone(), racer.clone());
    let media = ScriptedMedia::new(RamMedia::new(&disk))
        .with_sync_delay(Duration::from_millis(200))
        .with_hook(move |op, name, landing| {
            if op == MediaOp::Append
                && landing == Landing::After
                && name.starts_with("blobs/leases/")
                && let Some(lease) = target.get().copied()
                && spawned.lock().unwrap().is_none()
            {
                let blobs = aborter.get().unwrap().clone();
                *spawned.lock().unwrap() =
                    Some(std::thread::spawn(move || blobs.abort_staged(lease)));
            }
            Ok(())
        });
    let (store, _) = Store::open(media, config(1).with_blob_batch_bytes(64 << 10)).unwrap();
    blobs.set(store.blobs().clone()).ok().unwrap();
    let mut writer = store.blobs().writer().unwrap();
    let bytes = Seed::new(17).bytes(128 << 10);
    // The first batch creates the log whole, with no sync to race.
    writer.push(&bytes[..64 << 10]).unwrap();
    lease.set(writer.lease()).unwrap();
    let refused = writer.push(&bytes[64 << 10..]);
    let racer = racer.lock().unwrap().take().unwrap();
    racer.join().unwrap().unwrap();
    assert!(
        matches!(refused, Err(Error::LeaseMissing { .. })),
        "{refused:?}"
    );
    assert!(store.blobs().staged_leases().is_empty());
    let listed = RamMedia::new(&disk).list("blobs/leases").unwrap();
    assert!(listed.is_empty(), "no lease log came back: {listed:?}");
    // The sync of the removed log found no file: an answer, not a failure.
    store.blobs().put(b"after the race").unwrap();
}

/// Resuming does no prefix I/O. A failed verification at commit must
/// refuse publication and detach the lease for recovery or abort.
#[test]
fn a_corrupt_resumed_prefix_refuses_commit_and_leaves_the_lease_detached() {
    let disk = RamDisk::new();
    let (store, _) = open_ram(&disk, config(1));
    let lease = {
        let mut writer = store.blobs().writer().unwrap();
        writer.push(&Seed::new(14).bytes(64 << 10)).unwrap();
        writer.lease()
    };
    let (segment, at) = locate(&disk, &Seed::new(14).bytes(64));
    assert!(disk.corrupt(&segment, at, &[0xff; 8]));
    let resumed = store.blobs().resume(lease).unwrap();
    assert!(matches!(resumed.commit(), Err(Error::ChunkCorrupt { .. })));
    assert!(store.blobs().blob_ids().is_empty());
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

/// A collection pass runs while a flush syncs its segment, after the
/// batch's frames are appended but before the lease log names them: the
/// lease's in-flight chunks are obligations too, so the committed blob
/// reads back whole.
#[test]
fn a_collection_pass_during_a_flush_keeps_its_unlogged_chunks() {
    let disk = RamDisk::new();
    let blobs: Arc<OnceLock<BlobStore>> = Arc::default();
    let racer: Arc<Mutex<Option<JoinHandle<u64>>>> = Arc::default();
    let (collector, spawned) = (blobs.clone(), racer.clone());
    let media = ScriptedMedia::new(RamMedia::new(&disk))
        .with_sync_delay(Duration::from_millis(100))
        .with_hook(move |op, name, landing| {
            if op == MediaOp::Append
                && landing == Landing::After
                && name.starts_with("blobs/segments/")
                && spawned.lock().unwrap().is_none()
                && let Some(blobs) = collector.get().cloned()
            {
                *spawned.lock().unwrap() = Some(std::thread::spawn(move || {
                    let report = blobs.reclaim_within_budget(&[], ReclaimLimits::UNBOUNDED);
                    report.unwrap().chunks_removed
                }));
            }
            Ok(())
        });
    let (store, _) = Store::open(media, config(1).with_blob_batch_bytes(2 << 16)).unwrap();
    let bytes = Seed::new(19).bytes(3 << 16);
    let mut writer = store.blobs().writer().unwrap();
    blobs.set(store.blobs().clone()).ok().unwrap();
    writer.push(&bytes).unwrap();
    let removed = racer.lock().unwrap().take().unwrap().join().unwrap();
    assert_eq!(removed, 0, "the flush's chunks are owed to its lease");
    let blob = writer.commit().unwrap();
    assert_eq!(store.blobs().read_all(blob).unwrap(), bytes);
}
