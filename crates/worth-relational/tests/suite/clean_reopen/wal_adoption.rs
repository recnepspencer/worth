//! Distinguish an empty segment installed by checkpoint from a
//! replacement seen between a failed recovery and a power loss.
use super::*;
use crate::suite::gates::{Gated, GatedMedia};
use std::sync::Arc;
use worth_relational::Error;
use worth_store::Media;

#[test]
fn a_checkpointed_wal_needs_only_the_batch_sync_on_activation() {
    let disk = clean();
    let (home, _) = reopen(&disk);
    let base = home.store().durable_lsn();
    home.act(MAIN, |tx| tx.put_record(principal(7), vec![Value::UInt(9)]))
        .unwrap();
    let io = home.store().media_counters();
    assert_eq!(
        (
            io.writes,
            io.full_syncs,
            io.namespace_syncs,
            io.atomic_replaces
        ),
        (1, 1, 0, 2)
    );
    assert_eq!(home.store().durable_lsn(), base + 2);
    drop(home);
    disk.crash();
    let (home, report) = reopen(&disk);
    assert_eq!((report.epoch, report.replayed), (3, 2));
    assert_eq!(
        home.home_records().unwrap().get(principal(7)).unwrap(),
        Some(vec![Value::UInt(9)])
    );
}

#[test]
fn an_interrupted_header_recreation_must_sync_before_the_next_reservation() {
    let disk = clean();
    let media = RamMedia::new(&disk);
    let files = media.list("wal").unwrap();
    assert_eq!(files.len(), 1);
    let name = format!("wal/{}", files[0]);
    // Force recovery to recreate the missing, empty tip. Exit after its
    // header sync but before publishing its name, without losing power.
    media.remove(&name).unwrap();
    drop(media);
    let failed = GatedMedia::new(&disk, Gated::AdoptWal, &Arc::default());
    failed.fail_next(MediaOp::SyncNamespace, worth_store::Error::Crashed);
    assert!(matches!(
        Home::open_shared(failed, schema(), config(&clock())),
        Err(Error::Store(worth_store::Error::Crashed))
    ));
    assert_eq!(disk.crashes(), 0);
    assert!(disk.contents(&name).is_some());
    // This image looks clean. The manifest's recovery cut reaches the
    // checkpoint. It cannot certify the replacement segment.
    let (home, report) = reopen(&disk);
    assert!(!report.writer_active);
    assert_eq!(report.epoch, 2);
    home.act(MAIN, |tx| tx.put_record(principal(7), vec![Value::UInt(3)]))
        .unwrap();
    let io = home.store().media_counters();
    assert_eq!((io.full_syncs, io.namespace_syncs), (2, 1));
    drop(home);
    disk.crash();
    let (home, report) = reopen(&disk);
    assert_eq!((report.epoch, report.replayed), (4, 2));
    assert_eq!(
        home.home_records().unwrap().get(principal(7)).unwrap(),
        Some(vec![Value::UInt(3)])
    );
}
