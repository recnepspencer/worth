//! A batch copies each shared node at most once and edits owned nodes in place.
use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use worth_id::Stamp;
use worth_ptree::{CountAndMaxStamp, Edit, Node, NodeStore, PTree};

use crate::{stamp, Seed};

type Rows = PTree<u64, Stamp, CountAndMaxStamp, CountingStore>;

/// Heap nodes, counted through the public store seam. Clones share one count.
#[derive(Clone, Default)]
struct CountingStore(Rc<Cell<u64>>);

impl CountingStore {
    fn allocations(&self) -> u64 {
        self.0.get()
    }
}

impl NodeStore<u64, Stamp, CountAndMaxStamp> for CountingStore {
    fn store(
        &self,
        node: Node<u64, Stamp, CountAndMaxStamp>,
    ) -> Arc<Node<u64, Stamp, CountAndMaxStamp>> {
        self.0.set(self.0.get() + 1);
        Arc::new(node)
    }
}

fn built(rows: u64) -> (Rows, CountingStore) {
    let store = CountingStore::default();
    let mut tree = Rows::new(store.clone());
    tree.edit_batch((0..rows).map(|row| Edit::Put(row * 2, stamp(1))));
    (tree, store)
}

fn scattered(count: u64) -> Vec<Edit<u64, Stamp>> {
    let mut seed = Seed(0xba7c4);
    (0..count)
        .map(|_| Edit::Put(seed.below(20_000) | 1, stamp(9)))
        .collect()
}

#[test]
fn a_two_thousand_row_batch_copies_each_shared_node_at_most_once() {
    let (mut tree, store) = built(5_000);
    let snapshot = tree.clone();
    let before = store.allocations();
    tree.edit_batch(scattered(2_000));
    let batch = store.allocations() - before;

    // The same edits one at a time, with a snapshot held after each.
    let (mut one_by_one, single_store) = built(5_000);
    let mut snapshots = vec![one_by_one.clone()];
    let before = single_store.allocations();
    for edit in scattered(2_000) {
        one_by_one.edit_batch([edit]);
        snapshots.push(one_by_one.clone());
    }
    let single = single_store.allocations() - before;

    // Every leaf of the edited tree holds at least 16 entries.
    let node_ceiling = 2 * (tree.len() as u64 / 16 + 1);
    assert!(
        batch <= node_ceiling,
        "{batch} allocations for at most {node_ceiling} nodes"
    );
    assert!(
        batch * 4 < single,
        "batch {batch} vs one at a time {single}"
    );
    assert!(tree.iter().eq(one_by_one.iter()));
    assert_eq!(snapshot.len(), 5_000, "the snapshot is untouched");
    assert_eq!(snapshot.summary().max_stamp(), Some(stamp(1)));
    assert_eq!(tree.summary().max_stamp(), Some(stamp(9)));
}

#[test]
fn an_unshared_tree_is_edited_in_place() {
    let (mut tree, store) = built(5_000);
    let before = store.allocations();
    tree.edit_batch((0..2_000).map(|row| Edit::Put(row * 2, stamp(3))));
    assert_eq!(
        store.allocations(),
        before,
        "replacing values allocates no node"
    );
    assert_eq!(tree.len(), 5_000, "length is kept, not recounted");
    assert_eq!(tree.range_summary(&0..=&3_998).max_stamp(), Some(stamp(3)));
    assert_eq!(
        tree.range_summary(&4_000..=&9_998).max_stamp(),
        Some(stamp(1))
    );
}

#[test]
fn the_later_of_two_edits_to_one_key_wins() {
    let mut tree = Rows::new(CountingStore::default());
    tree.edit_batch([
        Edit::Put(1, stamp(1)),
        Edit::Remove(1),
        Edit::Put(2, stamp(2)),
    ]);
    tree.edit_batch([Edit::Remove(2), Edit::Put(2, stamp(5))]);
    assert!(tree.iter().eq([(&2, &stamp(5))]));
}

#[test]
fn range_summary_reports_the_newest_stamp_in_range() {
    let (mut tree, _) = built(5_000);
    tree.insert(4_001, stamp(40));
    tree.insert(8_001, stamp(80));
    let newest = |low: u64, high: u64| tree.range_summary(&low..=&high).max_stamp();
    assert_eq!(newest(0, 4_000), Some(stamp(1)));
    assert_eq!(newest(0, 4_001), Some(stamp(40)));
    assert_eq!(newest(4_002, 8_000), Some(stamp(1)));
    assert_eq!(newest(4_001, 9_999), Some(stamp(80)));
    assert_eq!(newest(20_000, 30_000), None);
}

#[test]
fn a_sparse_prune_refills_every_level_instead_of_burying_underfull_leaves() {
    let mut tree = Rows::new(CountingStore::default());
    tree.edit_batch((0..33_792).map(|row| Edit::Put(row, stamp(1))));
    tree.edit_batch((0..33_792).filter(|row| row % 1_024 != 0).map(Edit::Remove));
    assert_eq!(tree.len(), 33);
    assert!(tree
        .iter()
        .map(|(key, _)| *key)
        .eq((0..33).map(|k| k * 1_024)));
    // 33 entries fill two leaves under one root; a third level needs 512.
    assert_eq!(tree.height(), 2);
    assert_eq!(
        tree.visit(.., |_| true, |_, _| {}),
        3,
        "a root and two leaves"
    );
}
