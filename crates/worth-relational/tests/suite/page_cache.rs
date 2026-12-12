//! The public store exposes one decoded tree. Exercise the shared-home
//! boundary directly as well, including sparse slot and generation values.

#[path = "../../src/pages/cache.rs"]
mod cache;

use cache::{Ledger, NodeCache};
use std::sync::{Arc, Barrier};
use worth_id::HomeId;
use worth_ptree::{Count, Node, NodeStore};
use worth_relational::PagedTreeStore;
use worth_store::{PageRef, RamDisk, RamMedia, StorageBudgetEnvelope, Store, StoreConfig};

type Cache = NodeCache<u64, u64, Count>;
type Leaf = Node<u64, u64, Count, PageRef>;

fn page(id: u128) -> PageRef {
    PageRef::from_bytes(id.to_le_bytes())
}

fn leaf() -> Leaf {
    Leaf::leaf(vec![(1, 2)]).unwrap()
}

const BODY: usize = 21;
const CHARGE: u64 = (size_of::<Leaf>() + size_of::<(u64, u64)>() + BODY) as u64;

#[test]
fn scan_in_another_tree_preserves_the_hot_half_of_a_home() {
    let ledger = Arc::new(Ledger::new(16 * CHARGE));
    let hot = Cache::new(&ledger);
    let scan = Cache::new(&ledger);
    for i in 0..8 {
        hot.keep(page(i), leaf(), BODY);
        assert!(hot.get(page(i)).is_some());
    }
    for i in 0..160 {
        scan.keep(page(i), leaf(), BODY);
    }
    assert_eq!((0..8).filter(|&i| hot.get(page(i)).is_some()).count(), 8);
    assert!(scan.get(page(151)).is_none());
    assert!(scan.get(page(152)).is_some());
    assert_eq!(ledger.held(), 16 * CHARGE);
    drop(scan);
    assert_eq!(ledger.held(), 8 * CHARGE);
    drop(hot);
    assert_eq!(ledger.held(), 0);
}

#[test]
fn a_paged_tree_reuses_hot_decodes_and_replaces_one_hit_leaves_in_order() {
    let envelope = StorageBudgetEnvelope::new(64 << 10, 0, 32 << 10, 4 << 20).unwrap();
    let config = StoreConfig::new(HomeId::from_bytes([12; 16])).with_envelope(envelope);
    let (store, _) = Store::open(RamMedia::new(&RamDisk::new()), config).unwrap();
    let tree = PagedTreeStore::<u64, u64, Count>::new(store.pages().clone());
    let pages: Vec<_> = (0..100)
        .map(|i| {
            tree.persist(&Leaf::leaf((0..32).map(|k| (k, i)).collect()).unwrap())
                .unwrap()
        })
        .collect();
    let read = |i: usize| tree.load(&pages[i]).unwrap();
    let hot: Vec<_> = (0..7).map(read).collect();
    let budget = envelope.cache_bytes() / 4;
    assert!((budget * 4 / 10..=budget / 2).contains(&tree.decoded_bytes()));
    for (i, node) in hot.iter().enumerate() {
        assert!(Arc::ptr_eq(node, &read(i)));
    }
    read(7);
    let early_cold = read(8);
    for i in 9..100 {
        read(i);
        assert!(tree.decoded_bytes() <= budget);
    }
    let clone = tree.clone();
    for (i, node) in hot.iter().enumerate() {
        assert!(Arc::ptr_eq(node, &clone.load(&pages[i]).unwrap()));
    }
    assert!(!Arc::ptr_eq(&early_cold, &read(8)));
    assert_eq!(
        early_cold.len(),
        32,
        "eviction leaves outstanding readers valid"
    );
}

#[test]
fn byte_pressure_removes_only_whole_pages_and_bypasses_oversized_nodes() {
    let budget = 3 * CHARGE;
    let ledger = Arc::new(Ledger::new(budget));
    let a = Cache::new(&ledger);
    let b = Cache::new(&ledger);
    let pinned = a.keep(page(1), leaf(), BODY);
    b.keep(page(2), leaf(), BODY - 7);
    a.keep(page(3), leaf(), BODY + 7);
    assert_eq!(ledger.held(), budget);
    assert!(Arc::ptr_eq(&pinned, &a.get(page(1)).unwrap()));
    b.keep(page(4), leaf(), BODY);
    assert_eq!(ledger.held(), 2 * CHARGE);
    assert!(b.get(page(2)).is_none());
    assert!(a.get(page(3)).is_none());
    let large = b.keep(page(5), leaf(), BODY + 2 * CHARGE as usize + 1);
    assert_eq!(large.len(), 1);
    assert!(b.get(page(5)).is_none());
    assert!(Arc::ptr_eq(&pinned, &a.get(page(1)).unwrap()));
    assert_eq!(ledger.held(), 2 * CHARGE);
    b.keep(page(6), leaf(), BODY + 2 * CHARGE as usize);
    assert_eq!(ledger.held(), budget);
    assert!(a.get(page(1)).is_none());
    drop(b);
    assert_eq!(ledger.held(), 0);
    assert_eq!(pinned.len(), 1);
}

#[test]
fn generation_and_sparse_slot_bits_survive_branch_splits_and_collapse() {
    let ledger = Arc::new(Ledger::new(33 * CHARGE));
    let cache = Cache::new(&ledger);
    let mut ids = vec![0];
    ids.extend((0..32).map(|i| 15_u128 << (4 * i)));
    let nodes: Vec<_> = ids
        .iter()
        .map(|&id| cache.keep(page(id), leaf(), BODY))
        .collect();
    for (&id, node) in ids.iter().zip(&nodes) {
        assert!(Arc::ptr_eq(node, &cache.get(page(id)).unwrap()));
    }
    for i in 1..=33 {
        let id = u128::MAX - i;
        cache.keep(page(id), leaf(), BODY);
        assert!(cache.get(page(id)).is_some());
        assert_eq!(ledger.held(), 33 * CHARGE);
    }
    assert!(ids.into_iter().all(|id| cache.get(page(id)).is_none()));
}

#[test]
fn churn_keeps_only_resident_nodes_and_releases_each_trees_exact_charge() {
    let ledger = Arc::new(Ledger::new(10 * CHARGE));
    let cache = Cache::new(&ledger);
    let other = Cache::new(&ledger);
    for i in 0..100_000 {
        let owner = if i % 2 == 0 { &cache } else { &other };
        let node = owner.keep(page(i), leaf(), BODY);
        if i % 4 == 0 {
            owner.get(page(i)).unwrap();
        }
        assert_eq!(
            ledger.held(),
            CHARGE * u64::try_from((i + 1).min(10)).unwrap()
        );
        assert_eq!(Arc::strong_count(&node), 2);
    }
    let survivors = (99_960..100_000)
        .filter(|&i| cache.get(page(i)).is_some())
        .count();
    drop(other);
    assert_eq!(ledger.held(), CHARGE * survivors as u64);
    drop(cache);
    assert_eq!(ledger.held(), 0);
}

#[test]
fn concurrent_decodes_share_one_charge_and_never_publish_an_overrun() {
    let ledger = Arc::new(Ledger::new(8 * CHARGE));
    let cache = Cache::new(&ledger);
    let start = Barrier::new(4);
    std::thread::scope(|scope| {
        let workers: Vec<_> = (0..4)
            .map(|_| {
                scope.spawn(|| {
                    start.wait();
                    cache.keep(page(1), leaf(), BODY)
                })
            })
            .collect();
        let nodes: Vec<_> = workers
            .into_iter()
            .map(|thread| thread.join().unwrap())
            .collect();
        assert!(nodes.iter().all(|node| Arc::ptr_eq(node, &nodes[0])));
        assert_eq!(ledger.held(), CHARGE);
    });
    std::thread::scope(|scope| {
        for id in 0..4 {
            let (ledger, cache) = (&ledger, &cache);
            scope.spawn(move || {
                for i in 0..1000 {
                    let key = page(i * 4 + id);
                    cache.keep(key, leaf(), BODY + (i % 17) as usize);
                    cache.get(key);
                    assert!(ledger.held() <= 8 * CHARGE);
                }
            });
        }
    });
    drop(cache);
    assert_eq!(ledger.held(), 0);
}

#[test]
fn a_shifted_working_set_escapes_probation_by_the_third_pass() {
    // A occupies 75%. All three replacement sets exceed the spare 25%.
    let hits = [6, 10, 15].map(|width| {
        let ledger = Arc::new(Ledger::new(20 * CHARGE));
        let cache = Cache::new(&ledger);
        for i in 0..15 {
            cache.keep(page(i), leaf(), BODY);
            cache.get(page(i)).unwrap();
        }
        std::array::from_fn::<_, 4, _>(|_| {
            (20..20 + width)
                .filter(|&i| {
                    if cache.get(page(i)).is_some() {
                        true
                    } else {
                        cache.keep(page(i), leaf(), BODY);
                        false
                    }
                })
                .count()
        })
    });
    let steady = hits.map(|[_, _, third, fourth]| [third, fourth]);
    assert_eq!(
        steady,
        [[6, 6], [10, 10], [15, 15]],
        "hits per pass {hits:?}"
    );
}

#[test]
fn repeated_scans_and_a_hundred_thousand_one_hit_pages_leave_hot_pages_resident() {
    let ledger = Arc::new(Ledger::new(20 * CHARGE));
    let cache = Cache::new(&ledger);
    for i in 0..15 {
        cache.keep(page(i), leaf(), BODY);
        cache.get(page(i)).unwrap();
    }
    let check_hot = || {
        assert_eq!(
            (0..15).filter(|&i| cache.get(page(i)).is_some()).count(),
            15
        );
        assert_eq!(ledger.held(), 20 * CHARGE);
    };
    for _ in 0..4 {
        for i in 20..100 {
            assert!(cache.get(page(i)).is_none());
            cache.keep(page(i), leaf(), BODY);
        }
        check_hot();
    }
    for i in 100..100_100 {
        cache.keep(page(i), leaf(), BODY);
    }
    check_hot();
}

#[test]
fn history_remembers_at_most_one_key_per_resident_slot_and_matches_the_exact_tree_and_generation() {
    let ledger = Arc::new(Ledger::new(20 * CHARGE));
    let cache = Cache::new(&ledger);
    let other = Cache::new(&ledger);
    for i in 0..99_999 {
        cache.keep(page(i), leaf(), BODY);
    }
    let recent = page(99_999);
    let evicted = Arc::downgrade(&cache.keep(recent, leaf(), BODY));
    for i in 100_000..100_020 {
        cache.keep(page(i), leaf(), BODY);
    }
    // Exactly 100,000 evictions. The most recent 20 should be remembered.
    assert!(
        evicted.upgrade().is_none(),
        "even the newest ghost releases its node"
    );
    let oldest = page(99_980);
    let expired = page(99_979);
    let reused_slot = page((1_u128 << 64) | 99_999);
    let old = cache.keep(oldest, leaf(), BODY);
    cache.keep(expired, leaf(), BODY);
    other.keep(recent, leaf(), BODY);
    cache.keep(reused_slot, leaf(), BODY);
    let new = cache.keep(recent, leaf(), BODY);
    for i in 100_020..100_060 {
        cache.keep(page(i), leaf(), BODY);
    }
    assert!(Arc::ptr_eq(&old, &cache.get(oldest).unwrap()));
    assert!(Arc::ptr_eq(&new, &cache.get(recent).unwrap()));
    assert!(cache.get(expired).is_none());
    assert!(cache.get(reused_slot).is_none());
    assert!(other.get(recent).is_none());
    drop(cache);
    assert_eq!(ledger.held(), 0);
}
