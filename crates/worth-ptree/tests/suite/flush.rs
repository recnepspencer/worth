//! A flush persists exactly the nodes built since the last one, children
//! first, and never loads or revisits a persisted subtree.
use worth_ptree::{CountAndMaxStamp, Edit, HeapNodeStore, PTree};

use crate::paged_store::{Counts, PageStore};
use crate::tree_shape::assert_shape;
use crate::{stamp, PagedRows, Seed};

fn flushed(rows: u64) -> (PagedRows, PageStore<u64, worth_id::Stamp, CountAndMaxStamp>) {
    let store = PageStore::default();
    let built = PagedRows::new(store.clone())
        .edit_batch((0..rows).map(|row| Edit::Put(row * 2, stamp(1))))
        .expect("build");
    (built.flush().expect("flush"), store)
}

fn nodes(tree: &PagedRows) -> u64 {
    tree.visit(.., |_| true, |_, _| {}).expect("visit") as u64
}

#[test]
fn a_flush_persists_each_built_node_once_and_a_second_flush_nothing() {
    let store = PageStore::default();
    let built = PagedRows::new(store.clone())
        .edit_batch((0..2_000).map(|row| Edit::Put(row, stamp(1))))
        .expect("build");
    let before = store.counts();
    let flushed = built.flush().expect("flush");
    let first = store.since(before);
    assert_eq!(first.loads, 0, "a flush of a resident tree loads nothing");
    assert_eq!(first.persists, nodes(&flushed), "one persist per node");

    let before = store.counts();
    let again = flushed.flush().expect("flush");
    assert_eq!(
        store.since(before),
        Counts::default(),
        "a cold tree has nothing to persist"
    );
    assert_eq!(again.root_handle(), flushed.root_handle());
    assert!(
        built.root_handle().is_none(),
        "the resident tree flush was called on is unchanged"
    );
    assert_shape(&flushed);
}

#[test]
fn a_one_row_edit_of_a_flushed_tree_loads_and_persists_only_its_path() {
    let (flushed, store) = flushed(2_000);
    let height = assert_shape(&flushed) as u64;
    assert!(height >= 3, "the tree is {height} levels high");
    store.evict_all();

    let before = store.counts();
    let edited = flushed.insert(1_001, stamp(2)).expect("edit");
    let edit = store.since(before);
    assert!(
        edit.loads <= height,
        "{} loads for a path of {height}",
        edit.loads
    );
    assert_eq!(edit.persists, 0, "an edit persists nothing");

    let before = store.counts();
    let reflushed = edited.flush().expect("flush");
    let flush = store.since(before);
    assert_eq!(flush.loads, 0, "a flush never loads a cold subtree");
    assert!(
        flush.persists <= 2 * height,
        "{} persists for one edited path",
        flush.persists
    );
    assert_eq!(
        nodes(&reflushed),
        nodes(&flushed) - height + flush.persists,
        "every node off the edited path is the old page, shared rather than persisted again"
    );

    assert_eq!((flushed.len(), reflushed.len()), (2_000, 2_001));
    assert_eq!(flushed.get(&1_001).expect("read").map(|found| *found), None);
    assert_eq!(
        reflushed.get(&1_001).expect("read").map(|found| *found),
        Some(stamp(2))
    );
    assert_shape(&reflushed);
    assert_shape(&flushed);
}

fn scattered(count: u64) -> Vec<Edit<u64, worth_id::Stamp>> {
    let mut seed = Seed(0xba7c4);
    (0..count)
        .map(|_| Edit::Put(seed.below(20_000) | 1, stamp(9)))
        .collect()
}

#[test]
fn a_two_thousand_row_batch_persists_far_fewer_nodes_than_the_same_edits_one_at_a_time() {
    let (tree, store) = flushed(5_000);
    let before = store.counts();
    let batched = tree
        .edit_batch(scattered(2_000))
        .and_then(|tree| tree.flush())
        .expect("batch");
    let batch = store.since(before).persists;

    let (mut single, single_store) = flushed(5_000);
    let before = single_store.counts();
    for edit in scattered(2_000) {
        single = single
            .edit_batch([edit])
            .and_then(|tree| tree.flush())
            .expect("edit");
    }
    let one_at_a_time = single_store.since(before).persists;

    // Every leaf of the edited tree holds at least 16 entries.
    let node_ceiling = 2 * (batched.len() as u64 / 16 + 1);
    assert!(
        batch <= node_ceiling,
        "{batch} persists for at most {node_ceiling} nodes"
    );
    assert!(
        batch * 4 < one_at_a_time,
        "batch {batch} vs one at a time {one_at_a_time}"
    );
    assert!(batched
        .iter()
        .map(Result::unwrap)
        .eq(single.iter().map(Result::unwrap)));
    assert_eq!(
        tree.summary().max_stamp(),
        Some(stamp(1)),
        "the flushed tree is untouched"
    );
    assert_shape(&batched);
}

#[test]
fn a_heap_tree_flushes_into_heap_pages_and_reopens_from_its_root() {
    let built: PTree<u64, worth_id::Stamp, CountAndMaxStamp> = PTree::new(HeapNodeStore::new());
    let Ok(built) = built.edit_batch((0..1_500).map(|row| Edit::Put(row, stamp(row % 5))));
    let Ok(flushed) = built.flush();
    let root = flushed
        .root_handle()
        .expect("a flushed tree has a root handle")
        .clone();
    let reopened =
        PTree::from_cold_root(HeapNodeStore::new(), root, flushed.len(), flushed.summary());
    let Ok(edited) = reopened.remove(&7);
    assert!(built.iter().eq(reopened.iter()));
    assert_eq!((edited.len(), reopened.len()), (1_499, 1_500));
    assert_eq!(
        edited.range_summary(&0..=&9).map(|summary| summary.count()),
        Ok(9)
    );
}
