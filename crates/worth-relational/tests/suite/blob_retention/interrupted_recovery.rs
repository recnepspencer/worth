//! One checkpoint, a deleted branch retained by a tag, a durable suffix,
//! and an unfinished upload sharing its only chunk with a committed object.
use worth_relational::{no_note, DurabilityPolicy, Error, Home, MAIN};
use worth_store::{
    FaultEffect::{CrashAfter, CrashBefore},
    FaultPlan, Media, MediaOp, RamDisk, RamMedia, ReclaimLimits, SyncStrength,
};

use super::{clock, config, insert_blob, open, principal, reference, schema, sweep};

const SEGMENT: &str = "blobs/segments/0000000000000001.seg";

#[test]
fn interrupted_repairs_and_collection_respect_each_retained_root() {
    let disk = RamDisk::new();
    let clock = clock();
    let home = open(&disk, schema(), &clock);
    let branch = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, no_note)
        .unwrap();
    let shared = vec![71; 65536];
    let blobs = home.store().blobs();
    let tagged = blobs.put(&shared).unwrap();
    let (_, head) = insert_blob(&home, branch, tagged);
    let tag = principal(14);
    home.tag_frontier_expected(tag, None, head).unwrap();
    home.delete_branch::<Error>(branch, None, |_| Ok(()))
        .unwrap();
    let mut staged = blobs.writer().unwrap();
    staged.push(&shared).unwrap();
    staged.flush().unwrap();
    let lease = staged.lease();
    drop(staged);
    assert_eq!(blobs.staged_leases(), [lease]);
    home.checkpoint().unwrap();
    let suffix = blobs.put(b"s").unwrap();
    let key = principal(15);
    home.act(MAIN, |tx| tx.put_record(key, vec![reference(suffix)]))
        .unwrap();
    drop(home);
    let media = RamMedia::new(&disk);
    let valid = media.append(SEGMENT, b"torn").unwrap();
    media.sync(SEGMENT, SyncStrength::Full).unwrap();
    disk.crash();

    // Two reservations interrupt the truncate. The next reservation
    // expires the lease even though no Home has been returned.
    for (op, nth, edge) in [
        (MediaOp::Truncate, 1, CrashBefore),
        (MediaOp::Truncate, 1, CrashAfter),
        (MediaOp::SyncNamespace, 2, CrashBefore),
        (MediaOp::Remove, 1, CrashBefore),
        (MediaOp::Remove, 1, CrashAfter),
    ] {
        let plan = FaultPlan::crash_at(op, nth, edge);
        let before = disk.crashes();
        assert!(Home::open(RamMedia::with_faults(&disk, plan), schema(), config(&clock)).is_err());
        assert_eq!(disk.crashes(), before + 1);
    }
    assert_eq!(RamMedia::new(&disk).stat(SEGMENT).unwrap(), Some(valid));
    let reopen =
        |plan| Home::open(RamMedia::with_faults(&disk, plan), schema(), config(&clock)).unwrap();
    let (home, report) = reopen(FaultPlan::crash_at(MediaOp::Remove, 1, CrashBefore));
    assert_eq!((report.epoch, report.replayed), (7, 1));
    let check = |home: &Home| {
        assert!(home.branch(branch).is_err());
        assert_eq!(home.tag(tag).unwrap(), Some(head));
        assert_eq!(
            home.home_records().unwrap().get(key).unwrap(),
            Some(vec![reference(suffix)])
        );
        let blobs = home.store().blobs();
        assert!(blobs.staged_leases().is_empty());
        assert!(matches!(
            blobs.resume(lease),
            Err(worth_store::Error::LeaseMissing { .. })
        ));
        assert_eq!(blobs.read_all(tagged).unwrap(), shared);
        assert_eq!(blobs.read_all(suffix).unwrap(), b"s");
    };
    check(&home);
    // Collection publishes a new checkpoint before retiring the old index.
    let before = disk.crashes();
    assert!(home.reclaim_blobs(ReclaimLimits::UNBOUNDED).is_err());
    assert_eq!(disk.crashes(), before + 1);
    drop(home);
    let (home, report) = reopen(FaultPlan::none());
    assert_eq!(report.replayed, 0);
    check(&home);
    let pin = home.home_records().unwrap();
    home.act(MAIN, |tx| tx.delete_record(key)).unwrap();
    assert_eq!(sweep(&home), 0);
    assert_eq!(pin.get(key).unwrap(), Some(vec![reference(suffix)]));
    assert_eq!(home.store().blobs().read_all(suffix).unwrap(), b"s");
    drop(pin);
    assert_eq!(sweep(&home), 1);
    assert!(!home.store().blobs().contains(suffix).unwrap());
    assert_eq!(home.store().blobs().read_all(tagged).unwrap(), shared);
    home.tag_frontier_expected(tag, Some(head), home.branch(MAIN).unwrap().head())
        .unwrap();
    assert_eq!(sweep(&home), 1);
    drop(home);
    disk.crash();
    let (home, _) = reopen(FaultPlan::none());
    assert!(home.store().blobs().blob_ids().is_empty());
}
