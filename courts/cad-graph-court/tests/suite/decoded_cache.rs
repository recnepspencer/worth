//! Two typed trees share one home's budget. Count loads at the decode boundary.
#[path = "../../../../crates/worth-relational/src/pages/cache.rs"]
mod cache;

use cache::{Ledger, NodeCache};
use cad_graph_court::{allocations_during, Allocated};
use std::{hint::black_box, sync::Arc};
use worth_ptree::{Count, Node};
use worth_store::PageRef;
use worth_value::{Clock, SystemClock};

type Cache = NodeCache<u64, u64, Count>;
type Leaf = Node<u64, u64, Count, PageRef>;

fn page(id: u64) -> PageRef {
    PageRef::from_bytes(u128::from(id).to_le_bytes())
}

fn load(cache: &Cache, id: u64) -> Arc<Leaf> {
    let leaf = Node::leaf((0..32).map(|i| (i, id)).collect()).unwrap();
    cache.keep(page(id), leaf, 517)
}

fn measure(capacity: u64, scan: bool) -> Allocated {
    let probe = Arc::new(Ledger::new(u64::MAX));
    let one = Cache::new(&probe);
    load(&one, 0);
    let budget = capacity * probe.held();
    let ledger = Arc::new(Ledger::new(budget));
    let hot = Cache::new(&ledger);
    let cold = Cache::new(&ledger);
    let width = capacity / 2;
    for i in 0..width {
        load(&hot, i);
    }
    for i in 0..width {
        assert!(hot.get(page(i)).is_some());
    }
    // Keep the operation count fixed when the resident set grows tenfold.
    let scale = if cfg!(debug_assertions) { 1 } else { 64 };
    let rounds = if scan {
        10_240 * scale / (capacity * 4)
    } else {
        81_920 * scale / width
    };
    let clock = SystemClock::new();
    let start = clock.monotonic();
    let ((hits, reloads), allocated) = allocations_during(|| {
        let mut hits = 0;
        let mut reloads = 0;
        for round in 0..rounds {
            if scan {
                for i in 0..capacity * 4 {
                    let id = width + round * capacity * 4 + i;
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
            // Restore frequency before each next scan.
            if scan {
                for i in 0..width {
                    black_box(hot.get(page(i)).unwrap_or_else(|| {
                        reloads += 1;
                        load(&hot, i)
                    }));
                }
            }
        }
        (hits, reloads)
    });
    let elapsed = clock.monotonic().saturating_duration_since(start);
    println!("cap={capacity} scan={scan} hot={hits}/{} rewarm_misses={reloads} scan_loads={} {elapsed:?} {allocated:?}", rounds * width, if scan {rounds*capacity*4} else {0});
    assert!(ledger.held() <= budget);
    assert_eq!(hits, rounds * width);
    assert_eq!(reloads, 0);
    allocated
}

#[test]
fn warm_hits_allocate_nothing_and_scan_allocations_are_independent_of_capacity() {
    let small = measure(256, true);
    let large = measure(2560, true);
    assert!(large.count * 10 <= small.count * 11);
    assert!(large.bytes * 10 <= small.bytes * 11);
    for capacity in [256, 2560] {
        assert_eq!(measure(capacity, false), Allocated::default());
    }
}
