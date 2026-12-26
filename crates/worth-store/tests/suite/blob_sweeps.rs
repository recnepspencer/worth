//! A collection pass cut while no reference can be published, run beside
//! the commits that follow.

use worth_store::{BlobId, RamDisk, ReclaimLimits, Store};

use crate::{config, open_ram, Seed};

/// `count` blobs no longer young, so only references keep them.
fn aged(store: &Store, count: u64) -> Vec<BlobId> {
    let blobs = (0..count)
        .map(|n| store.blobs().put(&Seed::new(n).bytes(70_000)).unwrap())
        .collect();
    store.checkpoint(&[], store.last_lsn()).unwrap();
    blobs
}

#[test]
fn a_blob_pinned_after_the_cut_survives_the_pass_even_once_unpinned() {
    let (store, _) = open_ram(&RamDisk::new(), config(1));
    let blobs = aged(&store, 3);
    let sweep = store.blobs().begin_sweep().unwrap();
    // A commit pins what it names until it is published; the pass's live
    // set, complete at the cut, never hears of it.
    drop(store.blobs().reader(blobs[1]).unwrap().into_pin());
    let (report, settled) = sweep
        .reclaim(&[blobs[0]], ReclaimLimits::UNBOUNDED)
        .unwrap();
    assert_eq!(report.objects_removed, 1);
    assert_eq!(settled, None, "the spared blob waits for another pass");
    assert_eq!(
        store.blobs().read_all(blobs[1]).unwrap(),
        Seed::new(1).bytes(70_000)
    );
    assert!(!store.blobs().contains(blobs[2]).unwrap());
    let next = store
        .blobs()
        .reclaim_within_budget(&[blobs[0]], ReclaimLimits::UNBOUNDED)
        .unwrap();
    assert_eq!(next.objects_removed, 1, "nothing names it at the next cut");
}

#[test]
fn a_blob_pinned_at_the_cut_survives_the_pass_even_once_unpinned() {
    let (store, _) = open_ram(&RamDisk::new(), config(1));
    let blobs = aged(&store, 1);
    let pin = store.blobs().reader(blobs[0]).unwrap().into_pin();
    let sweep = store.blobs().begin_sweep().unwrap();
    drop(pin);
    let (report, _) = sweep.reclaim(&[], ReclaimLimits::UNBOUNDED).unwrap();
    assert_eq!(report.objects_removed, 0);
    assert!(store.blobs().contains(blobs[0]).unwrap());
}

#[test]
fn a_pass_that_leaves_nothing_owed_says_so_until_something_is_stored() {
    let (store, _) = open_ram(&RamDisk::new(), config(1));
    let blobs = aged(&store, 2);
    let pass = |limits| {
        let sweep = store.blobs().begin_sweep().unwrap();
        sweep.reclaim(&[blobs[0]], limits).unwrap()
    };
    let (report, settled) = pass(ReclaimLimits::new(1, u64::MAX));
    assert!(report.more_remaining && settled.is_none());
    let (_, settled) = pass(ReclaimLimits::UNBOUNDED);
    assert_eq!(settled, Some(store.blobs().revision()));
    store.blobs().put(b"new").unwrap();
    assert_ne!(settled, Some(store.blobs().revision()));
}

#[test]
fn a_pass_reads_no_record_of_the_blobs_it_keeps() {
    let disk = RamDisk::new();
    let (store, _) = open_ram(&disk, config(1));
    let mut blobs = aged(&store, 24);
    let dead = blobs.split_off(20);
    drop(store);
    // Reopened, so the chunk lists come from the index files too.
    let (store, _) = open_ram(&disk, config(1));
    let before = store.media_counters();
    let report = store
        .blobs()
        .reclaim_within_budget(&blobs, ReclaimLimits::UNBOUNDED)
        .unwrap();
    assert_eq!((report.objects_removed, report.chunks_removed), (4, 8));
    assert_eq!(store.media_counters().since(&before).reads, 0);
    for (n, blob) in (0..).zip(&blobs) {
        assert_eq!(
            store.blobs().read_all(*blob).unwrap(),
            Seed::new(n).bytes(70_000)
        );
    }
    assert!(!store.blobs().contains(dead[0]).unwrap());
}
