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
fn a_failed_segment_directory_sync_prevents_even_the_epoch_replace() {
    let (disk, _) = checkpoint();
    let media = GatedMedia::new(&disk, Gated::AdoptSegments, &Arc::default());
    let (home, report) = Home::open_shared(media.clone(), schema(), config(&clock())).unwrap();
    assert!(!report.writer_active);
    media.fail_next(MediaOp::SyncNamespace, worth_store::Error::Crashed);
    assert!(matches!(
        home.stage_blob(),
        Err(Error::Store(worth_store::Error::Crashed))
    ));
    let counters = home.store().media_counters();
    assert_eq!(
        (counters.writes, counters.syncs(), counters.atomic_replaces),
        (0, 0, 0)
    );
    assert!(!home.store().epoch_reserved());
}

#[test]
fn interruption_on_either_side_of_the_segment_directory_sync_issues_no_lease_or_stamp() {
    for (op, nth, edge, epoch) in [
        (MediaOp::SyncNamespace, 1, CrashBefore, 1),
        (MediaOp::SyncNamespace, 1, CrashAfter, 1),
        (MediaOp::AtomicReplace, 1, CrashBefore, 1),
        (MediaOp::AtomicReplace, 1, CrashAfter, 2),
    ] {
        let (disk, id) = checkpoint();
        let plan = FaultPlan::crash_at(op, nth, edge);
        let (home, report) = Home::open(
            RamMedia::with_faults(&disk, plan),
            schema(),
            config(&clock()),
        )
        .unwrap();
        assert!(!report.writer_active);
        assert_eq!(home.store().blobs().read_all(id).unwrap(), b"a");
        assert_eq!(home.store().media_counters().syncs(), 0);
        let blobs = home.store().blobs().clone();
        drop(home);
        assert!(blobs.writer().is_err(), "{plan:?}");
        assert_eq!(disk.crashes(), 1);
        assert!(blobs.staged_leases().is_empty());
        drop(blobs);
        let (home, report) = Home::open(RamMedia::new(&disk), schema(), config(&clock())).unwrap();
        assert_eq!((report.epoch, report.replayed), (epoch, 0), "{plan:?}");
        let lease = home.stage_blob().unwrap();
        assert_eq!(lease.lease().get() >> 32, u64::from(epoch + 1));
        assert_eq!(home.store().blobs().read_all(id).unwrap(), b"a");
    }
}

#[test]
fn a_torn_blob_segment_still_repairs_before_returning_the_checkpoint() {
    let (disk, id) = checkpoint();
    let media = RamMedia::new(&disk);
    let segment = "blobs/segments/0000000000000001.seg";
    let end = media.append(segment, b"torn").unwrap();
    media.sync(segment, SyncStrength::Full).unwrap();
    disk.crash();
    let (home, report) = Home::open(RamMedia::new(&disk), schema(), config(&clock())).unwrap();
    assert!(report.writer_active);
    assert_eq!(home.store().media_counters().truncations, 1);
    assert_eq!(RamMedia::new(&disk).stat(segment).unwrap(), Some(end));
    assert_eq!(home.store().blobs().read_all(id).unwrap(), b"a");
}
