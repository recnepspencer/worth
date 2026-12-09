//! Reads of a flushed tree load only what they visit, through the store, and
//! keep nothing: the store alone decides what stays in memory.
use worth_ptree::{CountAndMaxStamp, Edit, PTree};

use crate::paged_store::{Counts, PageStore};
use crate::tree_shape::assert_shape;
use crate::{stamp, PagedRows};

const ROWS: u64 = 20_000;

/// A flushed tree of `ROWS` rows reopened from its root handle, with its
/// height and an empty cache.
fn opened() -> (
    PagedRows,
    PageStore<u64, worth_id::Stamp, CountAndMaxStamp>,
    u64,
) {
    let store = PageStore::default();
    let flushed = PagedRows::new(store.clone())
        .edit_batch((0..ROWS).map(|row| Edit::Put(row, stamp(row % 97))))
        .and_then(|tree| tree.flush())
        .expect("build");
    let height = assert_shape(&flushed) as u64;
    store.evict_all();
    let root = *flushed.root_handle().expect("flushed");
    let tree = PTree::from_cold_root(store.clone(), root, flushed.len(), flushed.summary());
    (tree, store, height)
}

#[test]
fn opening_a_cold_root_reports_length_and_summary_without_a_load() {
    let store = PageStore::default();
    let flushed = PagedRows::new(store.clone())
        .edit_batch((0..ROWS).map(|row| Edit::Put(row, stamp(row % 97))))
        .and_then(|tree| tree.flush())
        .expect("build");
    let before = store.counts();
    let root = *flushed.root_handle().expect("flushed");
    let tree = PTree::from_cold_root(store.clone(), root, flushed.len(), flushed.summary());
    let snapshot = tree.clone();
    assert_eq!((tree.len(), tree.is_empty()), (ROWS as usize, false));
    assert_eq!(
        (tree.summary().count(), tree.summary().max_stamp()),
        (ROWS, Some(stamp(96)))
    );
    assert_eq!(snapshot.root_handle(), Some(&root));
    assert_eq!(store.since(before), Counts::default());
}

#[test]
fn a_lookup_loads_one_page_per_level_and_never_keeps_it() {
    let (tree, store, height) = opened();
    let before = store.counts();
    assert_eq!(
        tree.get(&12_345).expect("read").map(|found| *found),
        Some(stamp(12_345 % 97))
    );
    let first = store.since(before);
    assert_eq!((first.loads, first.decodes), (height, height));
    assert_eq!(
        store.held_outside_cache(),
        0,
        "the tree kept no loaded page"
    );

    let before = store.counts();
    assert_eq!(
        tree.get(&12_345).expect("read").map(|found| *found),
        Some(stamp(12_345 % 97))
    );
    let again = store.since(before);
    assert_eq!(
        (again.loads, again.decodes),
        (height, 0),
        "loaded again, served by the cache"
    );

    store.evict_all();
    let before = store.counts();
    let held = tree.get(&777).expect("read").expect("present");
    assert_eq!(
        store.since(before).decodes,
        height,
        "evicted pages are decoded again"
    );
    assert_eq!(
        store.held_outside_cache(),
        1,
        "only the leaf, while its value is held"
    );
    assert_eq!(*held, stamp(777 % 97));
    drop(held);
    assert_eq!(store.held_outside_cache(), 0);
    assert!(tree.get(&ROWS).expect("read").is_none());
}

#[test]
fn a_range_summary_loads_only_its_two_boundary_paths() {
    let (tree, store, height) = opened();
    for (low, high) in [
        (1_234, 18_765),
        (0, ROWS - 1),
        (7_000, 7_100),
        (5, 5),
        (9_999, 10_000),
    ] {
        let before = store.counts();
        let summary = tree.range_summary(&low..=&high).expect("summary");
        let loads = store.since(before).loads;
        assert!(
            loads <= 2 * height,
            "{loads} loads for {low}..={high} at height {height}"
        );
        let newest = (low..=high).map(|row| row % 97).max().map(stamp);
        assert_eq!(
            (summary.count(), summary.max_stamp()),
            (high - low + 1, newest)
        );
    }
    let before = store.counts();
    let entered = tree
        .visit(1_234..=18_765, |_| true, |_, _| {})
        .expect("visit") as u64;
    assert_eq!(
        store.since(before).loads,
        entered,
        "a visit loads each node it enters"
    );
    assert!(
        entered > 20 * height,
        "the summary skipped {entered} interior nodes"
    );
    assert_eq!(store.held_outside_cache(), 0);
}

#[test]
fn iterating_a_cold_tree_loads_each_page_once_and_keeps_none() {
    let (tree, store, _) = opened();
    let before = store.counts();
    assert!(tree
        .iter()
        .map(Result::unwrap)
        .map(|(row, _)| row)
        .eq(0..ROWS));
    assert_eq!(store.since(before).loads, store.pages() as u64);
    assert_eq!(store.held_outside_cache(), 0);
}
