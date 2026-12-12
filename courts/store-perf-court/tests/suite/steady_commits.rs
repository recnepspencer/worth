//! The WAL reuses its warm buffers. Each strict cohort appends and syncs
//! once. Receipt publication separately stages and replaces a manifest.

use std::sync::Barrier;

use store_perf_court::allocations_during;
use worth_store::{Commit, Durability, FsMedia, MediaCounterSnapshot, Store};

use crate::{config, scratch_dir};

const RECORD: [u8; 200] = [0x3c; 200];
// One manifest buffer plus FsMedia staging, confined path checks and rename.
// Measured 68 on Windows NTFS. Bound each publication independently.
const MAX_PUBLICATION_ALLOCATIONS: u64 = 72;

fn open_fs(name: &str) -> Store {
    let media = FsMedia::open(scratch_dir(name)).unwrap();
    Store::open(media, config()).unwrap().0
}

fn strict(store: &Store) {
    store
        .commit(&RECORD, Durability::StrictFullSync, ())
        .unwrap()
        .durable()
        .unwrap();
}

fn assert_cost(spent: MediaCounterSnapshot, records: u64, cohorts: u64, publications: u64) {
    // FsMedia counts the staged file flush inside atomic_replace. The
    // directory flush is also visible independently as a namespace sync.
    assert_eq!(spent.writes, cohorts);
    assert_eq!(spent.full_syncs, cohorts);
    assert_eq!(spent.barrier_syncs, 0);
    assert_eq!(spent.atomic_replaces, publications);
    assert_eq!(spent.namespace_syncs, publications);
    // One 24-byte frame header per payload and one rootless WRSTMAN4 per replace.
    assert_eq!(
        spent.write_bytes,
        records * (24 + RECORD.len() as u64) + publications * 129
    );
}

#[test]
fn steady_strict_commits_bound_allocations_and_publish_once_per_sync() {
    let store = open_fs("steady-strict");
    for _ in 0..16 {
        strict(&store);
    }
    let before = store.media_counters();
    for _ in 0..128 {
        let ((), allocations) = allocations_during(|| strict(&store));
        assert!(
            allocations <= MAX_PUBLICATION_ALLOCATIONS,
            "{allocations} allocations"
        );
    }
    assert_cost(store.media_counters().since(&before), 128, 128, 128);
}

fn buffer(store: &Store) {
    for _ in 0..63 {
        assert!(matches!(
            store.commit(&RECORD, Durability::MemoryOnly, ()),
            Ok(Commit::Pending(_))
        ));
    }
}

#[test]
fn buffered_records_allocate_nothing_and_share_one_sync_and_publication() {
    let store = open_fs("buffered-cohort");
    // Warm both tail buffers before comparing one and 64 records.
    for _ in 0..2 {
        buffer(&store);
        strict(&store);
    }
    let ((), single) = allocations_during(|| strict(&store));
    assert!(single <= MAX_PUBLICATION_ALLOCATIONS);
    let before = store.media_counters();
    let ((), buffered) = allocations_during(|| buffer(&store));
    assert_eq!(buffered, 0);
    assert_eq!(store.media_counters(), before);
    let ((), publication) = allocations_during(|| strict(&store));
    assert!(
        publication <= single,
        "{publication} allocations vs {single} for one record"
    );
    assert_cost(store.media_counters().since(&before), 64, 1, 1);
}

#[test]
fn concurrent_strict_commits_publish_at_most_once_per_synced_cohort() {
    let store = open_fs("concurrent-cohorts");
    let start = Barrier::new(8);
    let before = store.media_counters();
    std::thread::scope(|scope| {
        for _ in 0..8 {
            scope.spawn(|| {
                start.wait();
                for _ in 0..32 {
                    strict(&store);
                }
            });
        }
    });
    let spent = store.media_counters().since(&before);
    assert!((1..=256).contains(&spent.writes));
    assert!((1..=spent.writes).contains(&spent.atomic_replaces));
    assert_cost(spent, 256, spent.writes, spent.atomic_replaces);
}
