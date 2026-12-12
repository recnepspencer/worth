//! A failed load or persist refuses the whole operation as the store's
//! error: no panic, no partial tree, and every tree that existed before
//! still reads in full.
use std::collections::BTreeMap;

use worth_id::Stamp;
use worth_ptree::{CountAndMaxStamp, Edit};

use crate::paged_store::{Fault, PageStore};
use crate::tree_shape::assert_shape;
use crate::{reopened, stamp, PagedRows};

type Store = PageStore<u64, Stamp, CountAndMaxStamp>;

/// A cold tree of 3,000 rows, its oracle, and a batch that both splits and
/// merges leaves across several paths.
fn world() -> (
    PagedRows,
    Store,
    BTreeMap<u64, Stamp>,
    Vec<Edit<u64, Stamp>>,
) {
    let store = PageStore::default();
    let oracle: BTreeMap<u64, Stamp> = (0..3_000).map(|row| (row * 3, stamp(1))).collect();
    let built = PagedRows::new(store.clone())
        .edit_batch(oracle.iter().map(|(row, value)| Edit::Put(*row, *value)))
        .expect("build");
    let tree = reopened(&built);
    let mut edits: Vec<_> = (1_500..2_400).map(|row| Edit::Remove(row * 3)).collect();
    edits.extend((0..60).map(|row| Edit::Put(row * 150 + 1, stamp(2))));
    (tree, store, oracle, edits)
}

fn assert_reads_as(tree: &PagedRows, oracle: &BTreeMap<u64, Stamp>) {
    let entries: Vec<(u64, Stamp)> = tree
        .iter()
        .collect::<Result<_, _>>()
        .expect("every page loads");
    assert!(entries
        .iter()
        .map(|(row, value)| (row, value))
        .eq(oracle.iter()));
}

#[test]
fn every_failed_load_refuses_the_edit_and_leaves_the_tree_readable() {
    let (tree, store, oracle, edits) = world();
    let before = store.counts();
    let expected = tree.edit_batch(edits.clone()).expect("a dry run");
    let loads = store.since(before).loads;
    assert!(loads >= 6, "the batch loads {loads} pages");
    for allowed in 0..loads {
        store.fail_loads_after(allowed);
        let refused = tree.edit_batch(edits.clone());
        assert!(
            matches!(refused, Err(Fault::Injected)),
            "load {allowed} failed"
        );
        store.heal();
        assert_eq!(
            store.held_outside_cache(),
            0,
            "a refused edit keeps no page"
        );
    }
    assert_reads_as(&tree, &oracle);
    assert_shape(&tree);
    let edited = tree.edit_batch(edits).expect("the edit after the faults");
    assert!(edited
        .iter()
        .map(Result::unwrap)
        .eq(expected.iter().map(Result::unwrap)));
    assert_shape(&reopened(&edited));
}

#[test]
fn every_failed_persist_refuses_the_flush_and_a_later_flush_succeeds() {
    let (tree, store, oracle, edits) = world();
    let edited = tree.edit_batch(edits.clone()).expect("edit");
    let before = store.counts();
    edited.flush().expect("a dry run");
    let persists = store.since(before).persists;
    assert!(persists >= 4, "the flush persists {persists} pages");
    for allowed in 0..persists {
        store.fail_persists_after(allowed);
        assert!(
            matches!(edited.flush(), Err(Fault::Injected)),
            "persist {allowed} failed"
        );
        store.heal();
    }
    assert!(
        edited.root_handle().is_none(),
        "a refused flush leaves the tree unflushed"
    );
    let mut expected = oracle.clone();
    for edit in edits {
        match edit {
            Edit::Put(row, value) => expected.insert(row, value),
            Edit::Remove(row) => expected.remove(&row),
        };
    }
    assert_reads_as(&edited, &expected);
    assert_reads_as(&tree, &oracle);
    let flushed = edited.flush().expect("the flush after the faults");
    assert_shape(&flushed);
    assert_reads_as(&flushed, &expected);
}

#[test]
fn every_read_returns_a_failed_load_and_counts_need_no_load() {
    let (tree, store, oracle, _) = world();
    store.fail_loads_after(1);
    assert!(matches!(tree.get(&300), Err(Fault::Injected)));
    store.fail_loads_after(1);
    assert!(matches!(
        tree.range_summary(&10..=&8_000),
        Err(Fault::Injected)
    ));
    store.fail_loads_after(1);
    assert!(matches!(
        tree.visit(.., |_| true, |_, _| {}),
        Err(Fault::Injected)
    ));
    store.fail_loads_after(1);
    assert!(matches!(tree.height(), Err(Fault::Injected)));
    store.fail_loads_after(1);
    let mut entries = tree.iter();
    assert!(matches!(entries.next(), Some(Err(Fault::Injected))));
    assert!(entries.next().is_none(), "iteration ends at its failure");
    drop(entries);
    assert_eq!(store.held_outside_cache(), 0, "a failed read keeps no page");
    assert_eq!((tree.len(), tree.summary().count()), (3_000, 3_000));
    store.heal();
    assert_reads_as(&tree, &oracle);
}

#[test]
fn nearby_probes_only_answer_for_a_complete_resident_range() {
    let (cold, store, oracle, _) = world();
    let mut cursor = cold.range_cursor();
    store.fail_loads_after(0);
    assert!(cursor.resident(&(6..=15)).is_none());
    assert!(matches!(cold.get(&6), Err(Fault::Injected)));
    store.heal();
    assert!(cold.get(&6).expect("retry cold lookup").is_some());
    assert_eq!(store.held_outside_cache(), 0);

    let tree = PagedRows::new(store)
        .edit_batch(oracle.iter().map(|(k, v)| Edit::Put(*k, *v)))
        .expect("resident tree");
    let mut cursor = tree.range_cursor();
    assert!(cursor.resident(&(6..=15)).is_some());
    assert!(cursor.resident(&(6..=8_999)).is_none());
    let mut consumed = 6..=6;
    assert_eq!(consumed.next(), Some(6));
    assert_eq!(cursor.resident(&consumed), Some([].as_slice()));
    for start in (0..350).chain((0..350).rev()) {
        for end in [start, start + 2, start + 9, start + 150] {
            if let Some(found) = cursor.resident(&(start..=end)) {
                assert!(found
                    .iter()
                    .map(|(k, _)| k)
                    .eq(oracle.range(start..=end).map(|(k, _)| k)));
            }
        }
    }
}
