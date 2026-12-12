//! The adopted tip may be read immediately, but its name must be
//! durable before a writer can depend on it.
use super::*;
use worth_store::{
    FaultEffect::{CrashAfter, CrashBefore},
    FaultPlan, Media, MediaOp, RamMedia, SyncStrength,
};

fn checkpoint() -> (RamDisk, BlobId) {
    let disk = RamDisk::new();
    let home = open(&disk, schema(), &clock());
    let id = home.store().blobs().put(b"a").unwrap();
    insert_blob(&home, MAIN, id);
    home.close(no_record).unwrap();
    drop(home);
    (disk, id)
}

#[test]
fn a_fully_indexed_attachment_needs_no_directory_sync_on_first_update() {
    let (disk, id) = checkpoint();
    let (home, report) = Home::open(RamMedia::new(&disk), schema(), config(&clock())).unwrap();
    assert!(!report.writer_active);
    assert_eq!(home.store().blobs().read_all(id).unwrap(), b"a");
    assert_eq!(home.store().media_counters().syncs(), 0);
    home.act(MAIN, |tx| tx.put_record(principal(7), vec![reference(id)]))
        .unwrap();
    let io = home.store().media_counters();
    assert_eq!(
        (io.full_syncs, io.namespace_syncs, io.atomic_replaces),
        (1, 0, 2)
    );
    drop(home);
    disk.crash();
    let home = open(&disk, schema(), &clock());
    assert_eq!(
        home.home_records().unwrap().get(principal(7)).unwrap(),
        Some(vec![reference(id)])
    );
    assert_eq!(home.store().blobs().read_all(id).unwrap(), b"a");
}

const SEGMENT: &str = "blobs/segments/0000000000000001.seg";

/// A process exited after renaming the synced header but before flushing
/// the directory. Copy the actual first frame onto an otherwise clean Home.
fn interrupted_roll() -> RamDisk {
    let (source, _) = checkpoint();
    let bytes = source.contents(SEGMENT).unwrap();
    let len = u32::from_le_bytes(bytes[..4].try_into().unwrap()) as usize + 8;
    let disk = RamDisk::new();
    open(&disk, schema(), &clock()).close(no_record).unwrap();
    let media = RamMedia::new(&disk);
    media.write_at(SEGMENT, 0, &bytes[..len]).unwrap();
    media.sync(SEGMENT, SyncStrength::Full).unwrap();
    disk
}

#[test]
fn an_unindexed_roll_cannot_be_adopted_until_its_directory_sync_succeeds() {
    let disk = interrupted_roll();
    let media = GatedMedia::new(&disk, Gated::AdoptSegments, &Arc::default());
    media.fail_next(MediaOp::SyncNamespace, worth_store::Error::Crashed);
    assert!(matches!(
        Home::open_shared(media, schema(), config(&clock())),
        Err(Error::Store(worth_store::Error::Crashed))
    ));
    assert_eq!(disk.crashes(), 0);
    let (home, report) = Home::open(RamMedia::new(&disk), schema(), config(&clock())).unwrap();
    assert!(report.writer_active);
    let id = home.store().blobs().put(b"adopted").unwrap();
    drop(home);
    disk.crash();
    let home = open(&disk, schema(), &clock());
    assert_eq!(home.store().blobs().read_all(id).unwrap(), b"adopted");
}

#[test]
fn only_a_completed_directory_sync_preserves_the_interrupted_roll_on_power_loss() {
    for edge in [CrashBefore, CrashAfter] {
        let disk = interrupted_roll();
        // The retained WAL directory precedes the segment directory.
        let plan = FaultPlan::crash_at(MediaOp::SyncNamespace, 2, edge);
        assert!(Home::open(
            RamMedia::with_faults(&disk, plan),
            schema(),
            config(&clock())
        )
        .is_err());
        assert_eq!(disk.crashes(), 1);
        assert_eq!(disk.contents(SEGMENT).is_some(), matches!(edge, CrashAfter));
        let home = open(&disk, schema(), &clock());
        let id = home.store().blobs().put(b"after crash").unwrap();
        drop(home);
        disk.crash();
        let home = open(&disk, schema(), &clock());
        assert_eq!(home.store().blobs().read_all(id).unwrap(), b"after crash");
    }
}

#[test]
fn a_torn_blob_segment_still_repairs_before_returning_the_checkpoint() {
    let (disk, id) = checkpoint();
    let media = RamMedia::new(&disk);
    let segment = SEGMENT;
    let end = media.append(segment, b"torn").unwrap();
    media.sync(segment, SyncStrength::Full).unwrap();
    disk.crash();
    let (home, report) = Home::open(RamMedia::new(&disk), schema(), config(&clock())).unwrap();
    assert!(report.writer_active);
    assert_eq!(home.store().media_counters().truncations, 1);
    assert_eq!(RamMedia::new(&disk).stat(segment).unwrap(), Some(end));
    assert_eq!(home.store().blobs().read_all(id).unwrap(), b"a");
}
