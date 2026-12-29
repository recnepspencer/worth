//! Decoded nodes share the frame cache's one budget and one eviction policy.

use std::sync::{Arc, Barrier};

use worth_store::{
    DecodedCache, PageRef, RamDisk, RootPin, SharedCachePool, StorageBudgetEnvelope, Store,
};

use crate::{config, home, open_ram};

/// 64 KiB: 16 KiB per shard, so [`ROOM`] nodes of [`NODE`] bytes each.
const NODE: u64 = 1024;
const ROOM: usize = 16;

fn store() -> Store {
    let envelope = StorageBudgetEnvelope::new(64 << 10, 0, 32 << 10, 64 << 10).unwrap();
    open_ram(&RamDisk::new(), config(1).with_envelope(envelope)).0
}

/// Pages of one shard, so a test fills exactly one ring.
fn one_shard(pool: &SharedCachePool) -> impl Iterator<Item = PageRef> + '_ {
    (0_u64..)
        .filter(|&slot| pool.shard_of(home(1), slot) == 0)
        .map(|slot| PageRef::from_bytes(u128::from(slot).to_le_bytes()))
}

/// Reads each page once, decoding what the cache does not hold.
fn read(cache: &DecodedCache<u64>, pages: &[PageRef]) -> usize {
    let hit = |page: &&PageRef| {
        let kept = cache.get(**page).is_some();
        if !kept {
            cache.keep(**page, page.slot(), NODE);
        }
        kept
    };
    pages.iter().filter(hit).count()
}

#[test]
fn a_passing_scan_of_another_tree_leaves_the_working_set_decoded() {
    let store = store();
    let pages: Vec<_> = one_shard(store.pages().cache_pool()).take(64).collect();
    let (hot, scan) = (store.pages().decoded_cache(), store.pages().decoded_cache());
    read(&hot, &pages[..ROOM / 2]);
    assert_eq!(read(&hot, &pages[..ROOM / 2]), ROOM / 2);
    for passing in pages[ROOM..].chunks(ROOM / 2) {
        assert_eq!(read(&scan, passing), 0);
        assert_eq!(read(&hot, &pages[..ROOM / 2]), ROOM / 2);
    }
}

#[test]
fn a_shifted_working_set_replaces_the_one_nobody_reads_any_more() {
    let store = store();
    let pages: Vec<_> = one_shard(store.pages().cache_pool()).take(64).collect();
    for width in [4, 10, ROOM - 1] {
        let cache = store.pages().decoded_cache();
        for _ in 0..3 {
            read(&cache, &pages[..ROOM]);
        }
        let shifted = &pages[ROOM..ROOM + width];
        let passes: [usize; 6] = std::array::from_fn(|_| read(&cache, shifted));
        assert_eq!(passes[5], width, "hits per pass: {passes:?}");
    }
}

#[test]
fn a_node_larger_than_a_shard_is_answered_without_evicting_anything() {
    let store = store();
    let pages: Vec<_> = one_shard(store.pages().cache_pool()).take(4).collect();
    let cache = store.pages().decoded_cache();
    read(&cache, &pages[..3]);
    assert_eq!(*cache.keep(pages[3], 7, 16385), 7);
    assert!(cache.get(pages[3]).is_none());
    assert_eq!(read(&cache, &pages[..3]), 3);
    assert_eq!(store.pages().cache_pool().stats().decoded_bytes, 3 * NODE);
    // Exactly a shard fits, once everything else in it has left.
    cache.keep(pages[3], 7, 16384);
    assert!(cache.get(pages[3]).is_some());
    assert_eq!(read(&cache, &pages[..1]), 0);
}

#[test]
fn closing_a_decoded_cache_returns_its_exact_charge() {
    let store = store();
    let pool = store.pages().cache_pool();
    let pages: Vec<_> = one_shard(pool).take(ROOM).collect();
    let (one, other) = (store.pages().decoded_cache(), store.pages().decoded_cache());
    read(&one, &pages[..5]);
    read(&other, &pages[..3]);
    assert_eq!(pool.stats().decoded_bytes, 8 * NODE);
    let held = one.get(pages[0]).unwrap();
    drop(one);
    assert_eq!(pool.stats().decoded_bytes, 3 * NODE);
    assert_eq!(
        Arc::strong_count(&held),
        1,
        "only the reader still holds it"
    );
    drop(other);
    assert_eq!(pool.stats().decoded_bytes, 0);
}

#[test]
fn a_page_decoded_by_two_readers_at_once_is_kept_and_charged_once() {
    let store = store();
    let cache = store.pages().decoded_cache();
    let page = PageRef::from_bytes([0; 16]);
    let start = Barrier::new(4);
    let nodes: Vec<Arc<u64>> = std::thread::scope(|scope| {
        let readers: Vec<_> = (0..4)
            .map(|_| {
                scope.spawn(|| {
                    start.wait();
                    cache.keep(page, 1, NODE)
                })
            })
            .collect();
        readers.into_iter().map(|r| r.join().unwrap()).collect()
    });
    assert!(nodes.iter().all(|node| Arc::ptr_eq(node, &nodes[0])));
    assert_eq!(store.pages().cache_pool().stats().decoded_bytes, NODE);
}

#[test]
fn the_generation_of_a_reused_slot_names_its_own_node() {
    let store = store();
    let cache = store.pages().decoded_cache();
    let [old, new] = [1_u128, 2].map(|g| PageRef::from_bytes((g << 64).to_le_bytes()));
    cache.keep(old, 1, NODE);
    assert!(cache.get(new).is_none());
    cache.keep(new, 2, NODE);
    assert_eq!((*cache.get(old).unwrap(), *cache.get(new).unwrap()), (1, 2));
}

/// A decoded node can own a tree's root pin, whose drop takes the page
/// table's lock. A page write and a page read both evict under that lock.
#[test]
fn a_page_write_or_read_can_evict_a_node_that_owns_a_root_pin() {
    let store = store();
    let pages = store.pages();
    let root = pages.write(&[0; 100], &[]).unwrap();
    let cold: Vec<_> = (0..64)
        .map(|n| pages.write(&[n; 4000], &[]).unwrap())
        .collect();
    store
        .checkpoint(&[&[root][..], &cold].concat(), store.last_lsn())
        .unwrap();
    let cache: DecodedCache<RootPin> = pages.decoded_cache();
    let fill = || {
        for slot in 0..200_u64 {
            let page = PageRef::from_bytes(u128::from(slot).to_le_bytes());
            cache.keep(page, pages.pin_root(root).unwrap(), 400);
        }
        assert!(pages.cache_pool().stats().decoded_bytes > 0);
    };
    fill();
    let before = pages.cache_pool().stats().evictions;
    for page in &cold {
        pages.read(*page).unwrap();
    }
    fill();
    for n in 0..64 {
        pages.write(&[n; 4000], &[]).unwrap();
    }
    assert!(pages.cache_pool().stats().evictions > before);
}

#[test]
fn parallel_hits_protect_the_same_nodes_from_a_passing_scan() {
    let store = store();
    let pool = store.pages().cache_pool();
    let pages: Vec<_> = one_shard(pool).take(ROOM * 2).collect();
    let cache = store.pages().decoded_cache();
    let hot = &pages[..ROOM / 2];
    let held: Vec<_> = hot.iter().map(|p| cache.keep(*p, p.slot(), NODE)).collect();
    read(&cache, &pages[ROOM / 2..ROOM]);
    let start = Barrier::new(16);
    std::thread::scope(|scope| {
        for _ in 0..16 {
            scope.spawn(|| {
                start.wait();
                for (page, node) in hot.iter().zip(&held) {
                    assert!(Arc::ptr_eq(node, &cache.get(*page).unwrap()));
                }
            });
        }
    });
    read(&cache, &pages[ROOM..ROOM + ROOM / 2]);
    for (page, node) in hot.iter().zip(&held) {
        assert!(Arc::ptr_eq(node, &cache.get(*page).unwrap()));
    }
    assert_eq!(pool.stats().decoded_bytes, ROOM as u64 * NODE);
}
