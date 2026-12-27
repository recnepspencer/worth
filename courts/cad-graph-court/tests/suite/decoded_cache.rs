//! Two typed trees share one store's memory budget. Count loads at the
//! decode boundary.

use cad_graph_court::{allocations_during, Allocated, HOME};
use std::{hint::black_box, sync::Arc};
use worth_ptree::{Count, Node};
use worth_store::{
    DecodedCache, PageRef, RamDisk, RamMedia, StorageBudgetEnvelope, Store, StoreConfig,
};
use worth_value::{Clock, SystemClock};

type Leaf = Node<u64, u64, Count, PageRef>;
type Cache = DecodedCache<Leaf>;

/// What one node is charged: about its page, its entries and its header.
const CHARGE: u64 = 1024;

fn page(id: u64) -> PageRef {
    PageRef::from_bytes(u128::from(id).to_le_bytes())
}

fn load(cache: &Cache, id: u64) -> Arc<Leaf> {
    let leaf = Node::leaf((0..32).map(|i| (i, id)).collect()).unwrap();
    cache.keep(page(id), leaf, CHARGE)
}

fn measure(capacity: u64, scan: bool) -> Allocated {
    let budget = capacity * CHARGE;
    let envelope = StorageBudgetEnvelope::new(budget, 0, 0, 0).unwrap();
    let config = StoreConfig::new(HOME).with_envelope(envelope);
    let (store, _) = Store::open(RamMedia::new(&RamDisk::new()), config).unwrap();
    let hot: Cache = store.pages().decoded_cache();
    let cold: Cache = store.pages().decoded_cache();
    // Pages spread unevenly over the shards, so leave the fullest one room.
    let width = capacity / 4;
    // Fill every shard first, so nothing measured below is growth.
    if scan {
        for i in 0..capacity * 4 {
            load(&cold, u64::MAX - i);
        }
    }
    for i in 0..width {
        load(&hot, i);
    }
    for i in 0..width {
        assert!(hot.get(page(i)).is_some());
    }
    // Keep the operation count fixed when the resident set grows tenfold.
    let scale = if cfg!(debug_assertions) { 1 } else { 64 };
    let rounds = if scan {
        12_800 * scale / width
    } else {
        81_920 * scale / width
    };
    let clock = SystemClock::new();
    let start = clock.monotonic();
    let (hits, allocated) = allocations_during(|| {
        let mut hits = 0;
        for round in 0..rounds {
            if scan {
                for i in 0..width {
                    let id = (round + 1) * width + i;
                    assert!(cold.get(page(id)).is_none());
                    black_box(load(&cold, id));
                }
            }
            for i in 0..width {
                let node = if let Some(node) = hot.get(page(i)) {
                    hits += 1;
                    node
                } else {
                    load(&hot, i)
                };
                black_box(node);
            }
        }
        hits
    });
    let elapsed = clock.monotonic().saturating_duration_since(start);
    let wanted = rounds * width;
    println!("cap={capacity} scan={scan} hot={hits}/{wanted} {elapsed:?} {allocated:?}");
    assert!(store.pages().cache_pool().stats().decoded_bytes <= budget);
    assert_eq!(hits, wanted);
    allocated
}

#[test]
fn warm_hits_allocate_nothing_and_scan_allocations_are_independent_of_capacity() {
    let small = measure(2560, true);
    let large = measure(25_600, true);
    assert!(large.count * 10 <= small.count * 11);
    assert!(large.bytes * 10 <= small.bytes * 11);
    for capacity in [256, 2560] {
        assert_eq!(measure(capacity, false), Allocated::default());
    }
}
