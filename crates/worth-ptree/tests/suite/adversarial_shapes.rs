//! Extreme shapes keep every structural invariant: a tree grown past four
//! levels by monotonic keys and pruned by 99.9%, and single edits that
//! always land at one edge, checked through the store after every flush.
use std::collections::BTreeMap;

use worth_ptree::Edit;

use crate::paged_store::PageStore;
use crate::tree_shape::assert_shape;
use crate::{reopened, stamp, PagedRows};

fn assert_holds(tree: &PagedRows, oracle: &BTreeMap<u64, worth_id::Stamp>) {
    assert!(tree
        .iter()
        .map(Result::unwrap)
        .eq(oracle.iter().map(|(row, value)| (*row, *value))));
}

#[test]
fn growing_past_four_levels_then_pruning_all_but_a_thousandth_keeps_every_invariant() {
    let mut tree = PagedRows::new(PageStore::default());
    let mut oracle = BTreeMap::new();
    for batch in 0..12u64 {
        let rows = batch * 10_000..(batch + 1) * 10_000;
        oracle.extend(rows.clone().map(|row| (row, stamp(batch))));
        tree = reopened(
            &tree
                .edit_batch(rows.map(|row| Edit::Put(row, stamp(batch))))
                .expect("grow"),
        );
    }
    assert!(
        assert_shape(&tree) >= 4,
        "120,000 ascending keys rise past four levels"
    );

    let pruned: Vec<u64> = oracle
        .keys()
        .copied()
        .filter(|row| row % 1_000 != 0)
        .collect();
    pruned.iter().for_each(|row| {
        oracle.remove(row);
    });
    tree = reopened(
        &tree
            .edit_batch(pruned.into_iter().map(Edit::Remove))
            .expect("prune"),
    );
    assert_eq!(
        (tree.len(), assert_shape(&tree)),
        (120, 2),
        "120 entries refill two levels"
    );
    assert_holds(&tree, &oracle);

    tree = reopened(
        &tree
            .edit_batch((1..120).map(|at| Edit::Remove(at * 1_000)))
            .expect("prune"),
    );
    assert_eq!((tree.len(), assert_shape(&tree)), (1, 1));
    tree = reopened(&tree.remove(&0).expect("empty"));
    assert!(tree.is_empty() && tree.root_handle().is_none());
}

#[test]
fn single_edits_at_one_edge_with_frequent_flushes_keep_the_fill_bounds() {
    let mut tree = PagedRows::new(PageStore::default());
    let mut oracle = BTreeMap::new();
    for row in (0..2_000u64).rev() {
        tree = tree.insert(row, stamp(row)).expect("insert");
        oracle.insert(row, stamp(row));
        if row % 50 == 0 {
            tree = reopened(&tree);
            assert_shape(&tree);
        }
    }
    assert_holds(&tree, &oracle);
    for row in 0..1_990u64 {
        tree = tree.remove(&row).expect("remove");
        oracle.remove(&row);
        if row % 50 == 0 {
            tree = reopened(&tree);
            assert_shape(&tree);
        }
    }
    let tree = reopened(&tree);
    assert_eq!(assert_shape(&tree), 1, "ten entries fit one leaf");
    assert_holds(&tree, &oracle);
}
