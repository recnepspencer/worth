//! Distinguish an empty WAL segment a checkpoint installed, whose name it
//! synced before publishing it, from one a failed recovery recreated and
//! left unnamed on the platter: the first writer syncs only the latter.
use std::sync::Arc;

use worth_store::{Media, MediaOp};

use super::*;
use crate::suite::gates::{Gated, GatedMedia};

#[test]
fn a_checkpointed_wal_needs_only_the_batch_sync_on_activation() {
    let disk = clean();
    let (home, report) = reopen(&disk);
    let base = home.last_lsn().get();
    home.act(MAIN, |tx| tx.put_record(principal(7), vec![Value::UInt(9)]))
        .unwrap();
    let io = home.media_counters();
    // One WAL append+sync, one durable_tail write+sync; one manifest reservation, zero namespace syncs.
    assert_eq!(
        (
            io.writes,
            io.full_syncs,
            io.namespace_syncs,
            io.atomic_replaces
        ),
        (2, 2, 0, 1)
    );
    assert_eq!(home.last_lsn().get(), base + 2);
    drop(home);
    disk.crash();
    let (home, reopened) = reopen(&disk);
    assert_eq!(
        (reopened.epoch, reopened.replayed, reopened.writer_active),
        (report.epoch + 1, 2, false)
    );
    assert_eq!(record(&home), Some(vec![Value::UInt(9)]));
}

#[test]
fn an_interrupted_tip_recreation_must_sync_before_the_next_reservation() {
    let disk = clean();
    let media = RamMedia::new(&disk);
    let files = media.list("wal").unwrap();
    assert_eq!(files.len(), 1);
    let name = format!("wal/{}", files[0]);
    // Force recovery to recreate the missing, empty tip. Exit after its
    // header sync but before syncing its name, without losing power.
    media.remove(&name).unwrap();
    drop(media);
    let failed = GatedMedia::new(&disk, Gated::Adopt("wal"), &Arc::default());
    failed.fail_next(MediaOp::SyncNamespace, worth_store::Error::Crashed);
    assert!(Home::open_shared(failed, schema(), config(&clock())).is_err());
    assert_eq!(disk.crashes(), 0);
    assert!(disk.contents(&name).is_some());
    // This image looks clean: its recovery cut already reached the
    // checkpoint. That cut is what says the tip is not the checkpoint's.
    let (home, report) = reopen(&disk);
    assert!(!report.writer_active);
    unchanged(&home);
    home.act(MAIN, |tx| tx.put_record(principal(7), vec![Value::UInt(3)]))
        .unwrap();
    let io = home.media_counters();
    // The tip and its name, then the batch and durable_tail sync.
    assert_eq!((io.full_syncs, io.namespace_syncs), (3, 1));
    drop(home);
    disk.crash();
    let (home, reopened) = reopen(&disk);
    assert_eq!((reopened.epoch, reopened.replayed), (report.epoch + 1, 2));
    assert_eq!(record(&home), Some(vec![Value::UInt(3)]));
}
