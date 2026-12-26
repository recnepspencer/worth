//! Decoded tree nodes live in the store's one memory budget, beside its
//! page frames, whichever home and tree they belong to.

use std::sync::Arc;

use worth_id::HomeId;
use worth_ptree::{Count, Node, NodeBody, NodeStore};
use worth_relational::PagedTreeStore;
use worth_store::{
    PageRef, RamDisk, RamMedia, SharedCachePool, StorageBudgetEnvelope, Store, StoreConfig,
};

type Tree = PagedTreeStore<u64, u64, Count>;
type Leaf = Node<u64, u64, Count, PageRef>;

fn open(tag: u8, pool: &SharedCachePool) -> Store {
    let config = StoreConfig::new(HomeId::from_bytes([tag; 16])).with_cache_pool(pool.clone());
    Store::open(RamMedia::new(&RamDisk::new()), config)
        .unwrap()
        .0
}

fn leaf(value: u64) -> Leaf {
    Leaf::leaf((0..32).map(|key| (key, value)).collect()).unwrap()
}

#[test]
fn forty_homes_on_one_pool_keep_frames_and_decoded_nodes_within_its_cache_bytes() {
    let envelope = StorageBudgetEnvelope::new(256 << 10, 0, 32 << 10, 4 << 20).unwrap();
    let pool = SharedCachePool::new(envelope);
    let homes: Vec<(Store, Tree)> = (0..40)
        .map(|tag| {
            let store = open(tag, &pool);
            let tree = Tree::new(store.pages().clone());
            (store, tree)
        })
        .collect();
    let mut most = (0, 0);
    let mut check = || {
        let held = pool.stats();
        assert!(
            held.resident_bytes + held.decoded_bytes <= envelope.cache_bytes(),
            "{} frame and {} decoded bytes",
            held.resident_bytes,
            held.decoded_bytes
        );
        most = (
            most.0.max(held.resident_bytes),
            most.1.max(held.decoded_bytes),
        );
    };
    let mut pages = vec![Vec::new(); homes.len()];
    for round in 0..12_u64 {
        for ((store, tree), pages) in homes.iter().zip(&mut pages) {
            pages.push(tree.persist(&leaf(round)).unwrap());
            // Written back, so no home's unwritten frames fill a shard.
            store.checkpoint(pages, store.last_lsn()).unwrap();
            check();
            for (value, page) in pages.iter().enumerate() {
                let node = tree.load(page).unwrap();
                assert_eq!(node.len(), 32);
                check();
                if value % 2 == 0 {
                    store.pages().read(*page).unwrap();
                    check();
                }
            }
        }
    }
    let half = envelope.cache_bytes() / 2;
    assert!(most.0 > half / 2 && most.1 > half / 2, "peaks {most:?}");
    drop(homes);
    assert_eq!(pool.stats().decoded_bytes, 0);
}

#[test]
fn a_paged_tree_answers_hot_pages_from_the_same_decoded_nodes_across_clones() {
    let pool = SharedCachePool::new(StorageBudgetEnvelope::default());
    let store = open(12, &pool);
    let tree = Tree::new(store.pages().clone());
    let pages: Vec<_> = (0..8)
        .map(|value| tree.persist(&leaf(value)).unwrap())
        .collect();
    let hot: Vec<_> = pages.iter().map(|page| tree.load(page).unwrap()).collect();
    let held = pool.stats().decoded_bytes;
    assert!(held >= 8 * 32 * 16, "a leaf is charged for its entries");
    let clone = tree.clone();
    drop(tree);
    for (page, node) in pages.iter().zip(&hot) {
        assert!(Arc::ptr_eq(node, &clone.load(page).unwrap()));
    }
    assert_eq!(pool.stats().decoded_bytes, held);
    let other = Tree::new(store.pages().clone());
    assert!(!Arc::ptr_eq(&hot[0], &other.load(&pages[0]).unwrap()));
}

#[test]
fn an_evicted_node_stays_valid_for_the_reader_that_holds_it() {
    let envelope = StorageBudgetEnvelope::new(64 << 10, 0, 32 << 10, 4 << 20).unwrap();
    let pool = SharedCachePool::new(envelope);
    let store = open(12, &pool);
    let tree = Tree::new(store.pages().clone());
    let pages: Vec<_> = (0..200)
        .map(|value| tree.persist(&leaf(value)).unwrap())
        .collect();
    let read: Vec<_> = pages.iter().map(|page| tree.load(page).unwrap()).collect();
    let kept = pages
        .iter()
        .zip(&read)
        .filter(|(page, node)| Arc::ptr_eq(node, &tree.load(page).unwrap()))
        .count();
    assert!(kept < read.len() / 2, "{kept} nodes outlived the pressure");
    for (value, node) in (0..).zip(&read) {
        let NodeBody::Leaf(entries) = node.body() else {
            panic!("a leaf decoded as a branch");
        };
        assert!(entries.iter().all(|&(_, held)| held == value));
    }
}
