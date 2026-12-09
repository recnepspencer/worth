//! Gate 1: a warm frame-cache hit hands out the shared frame: no heap
//! allocation, no byte copy and no media read.

use std::sync::Arc;

use store_perf_court::allocations_during;
use worth_store::RamDisk;

use crate::open_ram;

#[test]
fn warm_page_hits_allocate_nothing_copy_nothing_and_read_nothing() {
    let disk = RamDisk::new();
    let (store, _) = open_ram(&disk);
    let page = store.pages().write(&[0xa5; 3000], &[]).unwrap();
    store.checkpoint(&[page], store.last_lsn()).unwrap();
    drop(store);

    // A cold open: the first read pages the frame in from the media.
    let (store, recovery) = open_ram(&disk);
    assert_eq!(recovery.roots(), [page]);
    let cold = store.media_counters();
    let first = store.pages().read(page).unwrap();
    assert_eq!(
        store.media_counters().since(&cold).reads,
        1,
        "the cold read pages the frame in once"
    );

    let warm = store.media_counters();
    let hits_before = store.pages().cache_pool().stats().hits;
    let (shared, allocations) = allocations_during(|| {
        (0..1_000).all(|_| Arc::ptr_eq(&store.pages().read(page).unwrap(), &first))
    });
    assert!(
        shared,
        "every hit hands out the cached frame itself, not a copy"
    );
    assert_eq!(allocations, 0, "a warm hit allocates nothing");
    assert_eq!(
        store.media_counters().since(&warm).reads,
        0,
        "a warm hit reads nothing"
    );
    assert_eq!(store.pages().cache_pool().stats().hits - hits_before, 1_000);
}
