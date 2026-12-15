//! A clean open adopts a blob segment tip without writing: it may be read
//! at once, but its name and tail must be durable before the reservation
//! that lets a writer depend on it publishes the epoch.
use std::sync::Arc;

use worth_home::Error as HomeError;
use worth_store::{
    BlobId,
    FaultEffect::{CrashAfter, CrashBefore},
    FaultPlan, Media, MediaOp, SyncStrength,
};
use worth_value::BlobRef;

use super::super::gates::{Gated, GatedMedia};
use super::*;

const SEGMENT: &str = "blobs/segments/0000000000000001.seg";

fn checkpoint() -> (RamDisk, BlobId) {
    let disk = RamDisk::new();
    let home = open(&disk, schema(), &clock());
    let id = home.blobs().put(b"a").unwrap();
    insert_blob(&home, 6, id);
    home.close().unwrap();
    drop(home);
    (disk, id)
}

/// Records `holder` holding blob `id`.
fn insert_blob(home: &Home, holder: u64, id: BlobId) {
    let blob = Value::blob(BlobRef::new(id.to_bytes(), id.to_bytes(), 1));
    home.act(MAIN, |tx| tx.put_record(principal(holder), vec![blob]))
        .unwrap();
}

#[test]
fn a_fully_indexed_attachment_needs_no_directory_sync_on_first_update() {
    let (disk, id) = checkpoint();
    let (home, report) = Home::open(RamMedia::new(&disk), schema(), config(&clock())).unwrap();
    assert!(!report.writer_active);
    assert_eq!(home.blobs().read_all(id).unwrap(), b"a");
    unchanged(&home);
    insert_blob(&home, 7, id);
    let io = home.media_counters();
    let syncs = (io.full_syncs, io.namespace_syncs, io.atomic_replaces);
    assert_eq!(syncs, (1, 0, 2));
    drop(home);
    disk.crash();
    let home = open(&disk, schema(), &clock());
    assert_eq!(home.blobs().read_all(id).unwrap(), b"a");
}

/// A process exited after renaming the synced header of a new segment but
/// before flushing its directory: the first frame of a real segment on an
/// otherwise clean home.
fn interrupted_roll() -> RamDisk {
    let (source, _) = checkpoint();
    let bytes = source.contents(SEGMENT).unwrap();
    let len = u32::from_le_bytes(bytes[..4].try_into().unwrap()) as usize + 8;
    let disk = RamDisk::new();
    open(&disk, schema(), &clock()).close().unwrap();
    let media = RamMedia::new(&disk);
    media.write_at(SEGMENT, 0, &bytes[..len]).unwrap();
    media.sync(SEGMENT, SyncStrength::Full).unwrap();
    disk
}

#[test]
fn an_unindexed_roll_is_adopted_only_by_a_reservation_whose_directory_sync_succeeds() {
    let disk = interrupted_roll();
    let media = GatedMedia::new(&disk, Gated::Adopt("blobs/segments"), &Arc::default());
    let home = Home::open_shared(media.clone(), schema(), config(&clock()))
        .unwrap()
        .0;
    unchanged(&home);
    media.fail_next(MediaOp::SyncNamespace, worth_store::Error::Crashed);
    assert!(matches!(
        home.blobs().put(b"refused"),
        Err(worth_store::Error::Crashed)
    ));
    assert!(matches!(
        home.act(MAIN, |tx| tx.put_record(principal(7), vec![Value::UInt(1)])),
        Err(HomeError::Store(worth_store::Error::Crashed))
    ));
    let epoch = home.epoch();
    drop((home, media));
    assert_eq!(disk.crashes(), 0);
    let (home, report) = Home::open(RamMedia::new(&disk), schema(), config(&clock())).unwrap();
    assert_eq!((report.writer_active, home.epoch()), (false, epoch));
    let id = home.blobs().put(b"adopted").unwrap();
    assert_eq!(home.media_counters().namespace_syncs, 1);
    drop(home);
    disk.crash();
    let home = open(&disk, schema(), &clock());
    assert_eq!(home.blobs().read_all(id).unwrap(), b"adopted");
}

#[test]
fn only_a_completed_directory_sync_preserves_the_interrupted_roll_on_power_loss() {
    for edge in [CrashBefore, CrashAfter] {
        let disk = interrupted_roll();
        let plan = FaultPlan::crash_at(MediaOp::SyncNamespace, 1, edge);
        let (home, report) = Home::open(
            RamMedia::with_faults(&disk, plan),
            schema(),
            config(&clock()),
        )
        .unwrap();
        assert!(!report.writer_active);
        assert!(home.blobs().put(b"interrupted").is_err());
        drop(home);
        assert_eq!(disk.crashes(), 1);
        assert_eq!(disk.contents(SEGMENT).is_some(), matches!(edge, CrashAfter));
        let home = open(&disk, schema(), &clock());
        let id = home.blobs().put(b"after crash").unwrap();
        drop(home);
        disk.crash();
        let home = open(&disk, schema(), &clock());
        assert_eq!(home.blobs().read_all(id).unwrap(), b"after crash");
    }
}

#[test]
fn a_torn_blob_segment_still_repairs_before_the_open_returns() {
    let (disk, id) = checkpoint();
    let media = RamMedia::new(&disk);
    let end = media.append(SEGMENT, b"torn").unwrap();
    media.sync(SEGMENT, SyncStrength::Full).unwrap();
    disk.crash();
    let (home, report) = Home::open(RamMedia::new(&disk), schema(), config(&clock())).unwrap();
    assert!(report.writer_active);
    assert_eq!(home.media_counters().truncations, 1);
    assert_eq!(RamMedia::new(&disk).stat(SEGMENT).unwrap(), Some(end));
    assert_eq!(home.blobs().read_all(id).unwrap(), b"a");
}
