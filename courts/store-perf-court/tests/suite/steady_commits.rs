//! Gate 2: after warmup a commit allocates nothing (the WAL tail reuses its
//! encode buffers and the media its open append handle), and each
//! group-commit cohort costs exactly one write and one full sync.

use std::sync::Barrier;

use store_perf_court::allocations_during;
use worth_store::{Durability, FsMedia, Store};

use crate::{config, scratch_dir};

const RECORD: [u8; 200] = [0x3c; 200];

fn open_fs(name: &str) -> Store {
    let media = FsMedia::open(scratch_dir(name)).unwrap();
    Store::open(media, config()).unwrap().0
}

#[test]
fn steady_strict_commits_allocate_nothing_and_cost_one_write_and_one_sync_each() {
    let store = open_fs("steady-strict");
    for _ in 0..16 {
        drop(
            store
                .commit(&RECORD, Durability::StrictFullSync, ())
                .unwrap(),
        );
    }
    let before = store.media_counters();
    let ((), allocations) = allocations_during(|| {
        for _ in 0..128 {
            drop(
                store
                    .commit(&RECORD, Durability::StrictFullSync, ())
                    .unwrap(),
            );
        }
    });
    let spent = store.media_counters().since(&before);
    assert_eq!(allocations, 0, "128 warm strict commits allocated");
    assert_eq!(
        (spent.writes, spent.full_syncs, spent.syncs()),
        (128, 128, 128)
    );
}

/// 63 buffered commits and one strict commit: one cohort of 64 records.
fn cohort(store: &Store) {
    for _ in 0..63 {
        drop(store.commit(&RECORD, Durability::MemoryOnly, ()).unwrap());
    }
    drop(
        store
            .commit(&RECORD, Durability::StrictFullSync, ())
            .unwrap(),
    );
}

#[test]
fn a_warm_cohort_of_buffered_commits_allocates_nothing_and_costs_one_write_and_one_sync() {
    let store = open_fs("buffered-cohort");
    // The tail double-buffers (committers encode into one buffer while the
    // leader writes the other), so warmup fills both.
    cohort(&store);
    cohort(&store);
    let before = store.media_counters();
    let ((), allocations) = allocations_during(|| cohort(&store));
    let spent = store.media_counters().since(&before);
    assert_eq!(allocations, 0, "a warm cohort of 64 commits allocated");
    assert_eq!(
        (spent.writes, spent.full_syncs, spent.syncs()),
        (1, 1, 1),
        "64 records in one cohort"
    );
}

#[test]
fn concurrent_strict_committers_share_cohorts_of_one_write_and_one_sync() {
    let store = open_fs("concurrent-cohorts");
    let start = Barrier::new(8);
    let before = store.media_counters();
    std::thread::scope(|scope| {
        for _ in 0..8 {
            scope.spawn(|| {
                start.wait();
                for _ in 0..32 {
                    drop(
                        store
                            .commit(&RECORD, Durability::StrictFullSync, ())
                            .unwrap(),
                    );
                }
            });
        }
    });
    let spent = store.media_counters().since(&before);
    assert_eq!(
        spent.writes, spent.full_syncs,
        "every cohort is one write and one full sync"
    );
    assert_eq!(spent.syncs(), spent.full_syncs);
    assert!(
        spent.writes <= 256,
        "{} cohorts for 256 commits",
        spent.writes
    );
}
