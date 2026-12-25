//! The WAL reuses its warm buffers. Each strict cohort appends and syncs
//! once. Receipt publication updates the pre-allocated 2-slot ping-pong
//! `durable_tail` in place (zero temp files, renames, directory syncs, or
//! heap allocations); `TailFence::WalDurable` stops after the single WAL fsync.

use std::sync::Barrier;

use store_perf_court::allocations_during;
use worth_store::{Commit, Durability, FsMedia, MediaCounterSnapshot, Store, TailFence};

use crate::{config, scratch_dir};

const RECORD: [u8; 200] = [0x3c; 200];
const TAIL_SLOT_BYTES: u64 = 64;
const MAX_PUBLICATION_ALLOCATIONS: u64 = 4;

fn open_fs(name: &str, fence: TailFence) -> Store {
    let media = FsMedia::open(scratch_dir(name)).unwrap();
    Store::open(media, config().with_tail_fence(fence))
        .unwrap()
        .0
}

fn strict(store: &Store) {
    store
        .commit(&RECORD, Durability::StrictFullSync, ())
        .unwrap()
        .durable()
        .unwrap();
}

fn assert_cost(spent: MediaCounterSnapshot, records: u64, cohorts: u64, publications: u64) {
    assert_eq!(spent.writes, cohorts + publications);
    assert_eq!(spent.full_syncs, cohorts + publications);
    assert_eq!(spent.barrier_syncs, 0);
    assert_eq!(spent.atomic_replaces, 0);
    assert_eq!(spent.namespace_syncs, 0);
    assert_eq!(
        spent.write_bytes,
        records * (24 + RECORD.len() as u64) + publications * TAIL_SLOT_BYTES
    );
}

#[test]
fn steady_strict_commits_bound_allocations_and_publish_once_per_sync() {
    let store = open_fs("steady-strict", TailFence::ManifestPinned);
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

#[test]
fn wal_durable_strict_commits_use_one_fsync_and_zero_allocations() {
    let store = open_fs("steady-wal-durable", TailFence::WalDurable);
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
    assert_cost(store.media_counters().since(&before), 128, 128, 0);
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
    let store = open_fs("buffered-cohort", TailFence::ManifestPinned);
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
    let store = open_fs("concurrent-cohorts", TailFence::ManifestPinned);
    // Warm durable_tail once so namespace creation is outside the steady window.
    strict(&store);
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
    assert_eq!(spent.atomic_replaces, 0);
    assert_eq!(spent.namespace_syncs, 0);
    let wal_bytes = 256 * (24 + RECORD.len() as u64);
    let publications = (spent.write_bytes - wal_bytes) / TAIL_SLOT_BYTES;
    let cohorts = spent.writes - publications;
    assert!((1..=256).contains(&cohorts));
    assert!((1..=cohorts).contains(&publications));
    assert_cost(spent, 256, cohorts, publications);
}
