//! Crashes during an upload, on media that models power loss: before a
//! batch flush, with a torn trailing segment or lease frame, on either side
//! of a commit, before a new lease log's name is durable, and a segment
//! sync that fails outright. Whatever survives reads back bit-exact, and a
//! staged upload resumes from its last durable batch.

use std::sync::mpsc;
use std::sync::{Arc, Barrier};
use std::thread;
use std::time::Duration;

use worth_store::{BlobStore, Error, MediaOp, RamDisk, RamMedia, Store, StoreConfig};

use crate::suite::blob_disk::{is_lease_log, is_segment, lease_logs};
use crate::{config, open_ram, ScriptedMedia, Seed};

const CHUNK: usize = 64 << 10;

/// Four-chunk batches.
fn batched() -> StoreConfig {
    config(1).with_blob_batch_bytes(4 * CHUNK)
}

/// Opens `disk` through media that stops at the `nth` `op` on a name
/// `matches` accepts, landing only `torn` bytes of it.
fn stopping(
    disk: &RamDisk,
    op: MediaOp,
    matches: fn(&str) -> bool,
    nth: u64,
    torn: Option<usize>,
) -> Store {
    let media = ScriptedMedia::new(RamMedia::new(disk)).stopping_at_named(op, matches, nth, torn);
    Store::open(media, batched()).unwrap().0
}

/// Resumes the one staged upload of `bytes`, checks it continues from
/// `durable` bytes, finishes it, and checks the blob.
fn finish(blobs: &BlobStore, bytes: &[u8], durable: usize) {
    let [lease] = blobs.staged_leases()[..] else {
        panic!("one staged lease: {:?}", blobs.staged_leases());
    };
    let mut writer = blobs.resume(lease).unwrap();
    assert_eq!(writer.durable_len(), durable as u64);
    writer.push(&bytes[durable..]).unwrap();
    let blob = writer.commit().unwrap();
    assert_eq!(blobs.read_all(blob).unwrap(), bytes);
    assert!(blobs.verify(blob).unwrap());
    let scrub = blobs.scrub_step(usize::MAX).unwrap();
    assert!(scrub.completed_pass && scrub.corrupt_chunks.is_empty());
}

/// Power fails as the second batch is appended: the first batch is
/// durable and the upload resumes from it.
#[test]
fn a_crash_before_a_batch_flush_resumes_from_the_last_flushed_batch() {
    let disk = RamDisk::new();
    let bytes = Seed::new(1).bytes(10 * CHUNK + 77);
    {
        let store = stopping(&disk, MediaOp::Append, is_segment, 2, None);
        let mut writer = store.blobs().writer().unwrap();
        assert!(writer.push(&bytes).is_err(), "the media stopped");
    }
    disk.crash();
    let (store, _) = open_ram(&disk, batched());
    finish(store.blobs(), &bytes, 4 * CHUNK);
}

/// The process dies while the second batch's frames are half appended: a
/// whole unsynced frame and a torn one survive. Reopening indexes the whole
/// frame, cuts the torn one off, and appends continue after it.
#[test]
fn a_torn_trailing_segment_frame_is_cut_off_and_appends_continue() {
    let disk = RamDisk::new();
    let bytes = Seed::new(2).bytes(10 * CHUNK + 77);
    let torn = CHUNK + 100 + CHUNK / 2;
    {
        let store = stopping(&disk, MediaOp::Append, is_segment, 2, Some(torn));
        let mut writer = store.blobs().writer().unwrap();
        assert!(writer.push(&bytes).is_err());
    }
    let (store, _) = open_ram(&disk, batched());
    assert_eq!(
        store.blobs().inventory().unwrap().chunks,
        5,
        "the first batch, and the one whole frame of the second"
    );
    finish(store.blobs(), &bytes, 4 * CHUNK);
    drop(store);
    disk.crash();
    let (store, _) = open_ram(&disk, batched());
    let blobs = store.blobs();
    assert_eq!(blobs.read_all(blobs.blob_ids()[0]).unwrap(), bytes);
}

/// The process dies while the second batch's ids are half appended to the
/// lease log: replay keeps the first batch, cuts the torn frame off, and
/// later batches append after it.
#[test]
fn a_torn_trailing_lease_frame_is_cut_off_and_the_upload_resumes() {
    let disk = RamDisk::new();
    let bytes = Seed::new(3).bytes(14 * CHUNK + 5);
    {
        let store = stopping(&disk, MediaOp::Append, is_lease_log, 2, Some(20));
        let mut writer = store.blobs().writer().unwrap();
        assert!(writer.push(&bytes).is_err());
    }
    let (store, _) = open_ram(&disk, batched());
    // The header and one refs frame of four ids.
    assert_eq!(lease_logs(&disk), [29 + 13 + 4 * 32]);
    let [lease] = store.blobs().staged_leases()[..] else {
        panic!("one staged lease");
    };
    let mut writer = store.blobs().resume(lease).unwrap();
    assert_eq!(writer.durable_len(), 4 * CHUNK as u64);
    writer.push(&bytes[4 * CHUNK..12 * CHUNK]).unwrap();
    drop(writer);
    drop(store);
    disk.crash();
    let (store, _) = open_ram(&disk, batched());
    finish(store.blobs(), &bytes, 12 * CHUNK);
}

/// Power fails as the commit syncs its segment: the blob never became
/// durable, the upload is still staged, and resuming it commits the same
/// blob.
#[test]
fn a_crash_before_the_commit_is_durable_leaves_the_upload_staged() {
    let disk = RamDisk::new();
    let bytes = Seed::new(4).bytes(6 * CHUNK + 300);
    {
        let store = stopping(&disk, MediaOp::Sync, is_segment, 2, None);
        let mut writer = store.blobs().writer().unwrap();
        writer.push(&bytes).unwrap();
        assert!(writer.commit().is_err());
    }
    disk.crash();
    let (store, _) = open_ram(&disk, batched());
    assert!(store.blobs().blob_ids().is_empty());
    finish(store.blobs(), &bytes, 4 * CHUNK);
}

/// Power fails once the commit's segment sync returned, before its lease
/// log is deleted: the blob is durable, and reopening retires the log its
/// object frame names instead of offering the upload again.
#[test]
fn a_crash_after_the_commit_is_durable_keeps_the_blob_and_retires_the_lease() {
    let disk = RamDisk::new();
    let bytes = Seed::new(5).bytes(6 * CHUNK + 300);
    let blob = {
        let store = stopping(&disk, MediaOp::Remove, is_lease_log, 1, None);
        let mut writer = store.blobs().writer().unwrap();
        writer.push(&bytes).unwrap();
        writer.commit().unwrap()
    };
    disk.crash();
    assert_eq!(lease_logs(&disk).len(), 1, "the log outlived the commit");
    let (store, _) = open_ram(&disk, batched());
    assert!(store.blobs().staged_leases().is_empty());
    assert!(lease_logs(&disk).is_empty());
    assert_eq!(store.blobs().read_all(blob).unwrap(), bytes);
}

fn is_leases_dir(name: &str) -> bool {
    name == "blobs/leases"
}

/// The process dies as a new lease log's first batch is synced, or after
/// that but before the leases directory is. Reopening syncs the log and
/// the directory, so the staged upload it reports survives a power loss
/// right away, or after the resumed upload's next batch (appending to an
/// existing log never syncs the directory).
#[test]
fn a_lease_log_never_synced_whole_survives_a_later_power_loss() {
    let stops: [(MediaOp, fn(&str) -> bool); 2] = [
        (MediaOp::Sync, is_lease_log),
        (MediaOp::SyncNamespace, is_leases_dir),
    ];
    for (op, matches) in stops {
        for resume_first in [false, true] {
            a_new_lease_log_stopped_at(op, matches, resume_first);
        }
    }
}

fn a_new_lease_log_stopped_at(op: MediaOp, matches: fn(&str) -> bool, resume_first: bool) {
    let disk = RamDisk::new();
    let bytes = Seed::new(6).bytes(10 * CHUNK + 9);
    {
        let store = stopping(&disk, op, matches, 1, None);
        let mut writer = store.blobs().writer().unwrap();
        assert!(writer.push(&bytes).is_err(), "the media stopped");
    }
    let (store, _) = open_ram(&disk, batched());
    let [lease] = store.blobs().staged_leases()[..] else {
        panic!("one staged lease");
    };
    let mut durable = 4 * CHUNK;
    if resume_first {
        let mut writer = store.blobs().resume(lease).unwrap();
        assert_eq!(writer.durable_len(), durable as u64);
        writer.push(&bytes[durable..8 * CHUNK]).unwrap();
        durable = 8 * CHUNK;
        assert_eq!(writer.durable_len(), durable as u64);
    }
    drop(store);
    disk.crash();
    let (store, _) = open_ram(&disk, batched());
    finish(store.blobs(), &bytes, durable);
}

/// The commit's segment sync fails with an I/O error. The device may have
/// dropped the unsynced pages while marking them clean, so a retried sync
/// could report lost frames durable: the failed blob is unindexed, the
/// blob store refuses every later write and read, and after a reopen the
/// upload resumes from its last flush.
#[test]
fn a_failed_segment_sync_poisons_the_blob_store_until_it_reopens() {
    let disk = RamDisk::new();
    let bytes = Seed::new(7).bytes(6 * CHUNK + 300);
    {
        let media = ScriptedMedia::new(RamMedia::new(&disk)).failing_once_at_named(
            MediaOp::Sync,
            is_segment,
            2,
        );
        let (store, _) = Store::open(media, batched()).unwrap();
        let blobs = store.blobs();
        let mut writer = blobs.writer().unwrap();
        writer.push(&bytes).unwrap();
        assert!(matches!(writer.commit(), Err(Error::Media { .. })));
        assert!(
            blobs.blob_ids().is_empty(),
            "the failed commit is unindexed"
        );
        assert!(matches!(blobs.put(b"after"), Err(Error::Poisoned)));
        assert!(matches!(blobs.scrub_step(1), Err(Error::Poisoned)));
        let lease = blobs.staged_leases()[0];
        assert!(matches!(blobs.resume(lease), Err(Error::Poisoned)));
        assert!(matches!(blobs.abort_staged(lease), Err(Error::Poisoned)));
        assert_eq!(blobs.staged_leases(), [lease], "the refused abort kept it");
    }
    disk.crash();
    let (store, _) = open_ram(&disk, batched());
    finish(store.blobs(), &bytes, 4 * CHUNK);
}

/// The media crashes as a dropped writer's flush syncs its segment, an
/// error the drop cannot report: the store's next blob operation reports
/// the crash, not a poisoning.
#[test]
fn a_crash_under_a_dropped_writers_flush_is_reported_as_a_crash() {
    let disk = RamDisk::new();
    let store = stopping(&disk, MediaOp::Sync, is_segment, 1, None);
    let mut writer = store.blobs().writer().unwrap();
    writer.push(&Seed::new(8).bytes(CHUNK)).unwrap();
    drop(writer);
    assert!(matches!(store.blobs().put(b"after"), Err(Error::Crashed)));
}

/// Two writers' commits sync the same segment. The first sync fails with an
/// I/O error while the second writer's runs, and the device may report the
/// second clean although the failure dropped its pages: the second commit
/// must wait for the failure and refuse, never report its blob durable.
#[test]
fn a_commit_syncing_alongside_a_failed_segment_sync_refuses() {
    let (entered, release) = (Arc::new(Barrier::new(2)), Arc::new(Barrier::new(2)));
    let media = ScriptedMedia::new(RamMedia::new(&RamDisk::new()))
        .failing_once_at_named(MediaOp::Sync, is_segment, 1)
        .holding_the_failure(entered.clone(), release.clone());
    let (store, _) = Store::open(media, batched()).unwrap();
    let put = |seed: u64| {
        let blobs = store.blobs().clone();
        move || blobs.put(&Seed::new(seed).bytes(CHUNK + 5))
    };
    let first = thread::spawn(put(10));
    entered.wait();
    let (sender, outcome) = mpsc::channel();
    let second = put(11);
    let second = thread::spawn(move || sender.send(second()).unwrap());
    // The second commit must still be waiting while the failure is held.
    let early = outcome.recv_timeout(Duration::from_millis(300));
    release.wait();
    assert!(matches!(first.join().unwrap(), Err(Error::Media { .. })));
    let late = early.or_else(|_| outcome.recv()).unwrap();
    second.join().unwrap();
    assert!(matches!(late, Err(Error::Poisoned)), "{late:?}");
}

/// A commit's segment sync fails and is held before it poisons while a
/// checkpoint runs. The checkpoint waits at the sync gate instead of
/// syncing that segment again (a sync the device may report clean over the
/// dropped pages) and persisting an index file that names the lost blob.
/// After a power loss the blob is not indexed and the upload resumes.
#[test]
fn a_checkpoint_never_syncs_past_a_failed_segment_sync() {
    let disk = RamDisk::new();
    let bytes = Seed::new(12).bytes(5 * CHUNK + 5);
    let (entered, release) = (Arc::new(Barrier::new(2)), Arc::new(Barrier::new(2)));
    {
        let media = ScriptedMedia::new(RamMedia::new(&disk))
            .failing_once_at_named(MediaOp::Sync, is_segment, 2)
            .holding_the_failure(entered.clone(), release.clone());
        let (store, _) = Store::open(media, batched()).unwrap();
        let store = &store;
        thread::scope(|scope| {
            let first = scope.spawn(|| {
                let mut writer = store.blobs().writer().unwrap();
                writer.push(&bytes).unwrap();
                writer.commit()
            });
            entered.wait();
            let (sender, outcome) = mpsc::channel();
            scope.spawn(move || {
                let checkpoint = store.checkpoint(&[], store.last_lsn());
                sender.send(checkpoint.map(drop)).unwrap();
            });
            // The checkpoint must still be waiting while the failure is held.
            let early = outcome.recv_timeout(Duration::from_millis(300));
            release.wait();
            assert!(matches!(first.join().unwrap(), Err(Error::Media { .. })));
            let late = early.or_else(|_| outcome.recv()).unwrap();
            assert!(matches!(late, Err(Error::Poisoned)), "{late:?}");
        });
    }
    disk.crash();
    let (store, _) = open_ram(&disk, batched());
    assert!(
        store.blobs().blob_ids().is_empty(),
        "the lost blob is not indexed"
    );
    finish(store.blobs(), &bytes, 4 * CHUNK);
}
