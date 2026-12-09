//! A batch applies its edits as one change: the later edit of a key wins,
//! summaries follow, and pruning refills every level.
use worth_id::Stamp;
use worth_ptree::{CountAndMaxStamp, Edit, HeapNodeStore, PTree};

use crate::stamp;

type Rows = PTree<u64, Stamp, CountAndMaxStamp>;

fn built(rows: u64) -> Rows {
    let Ok(tree) = Rows::new(HeapNodeStore::new())
        .edit_batch((0..rows).map(|row| Edit::Put(row * 2, stamp(1))));
    tree
}

#[test]
fn replacing_values_keeps_the_length_and_moves_the_newest_stamp() {
    let tree = built(5_000);
    let Ok(edited) = tree.edit_batch((0..2_000).map(|row| Edit::Put(row * 2, stamp(3))));
    assert_eq!(edited.len(), 5_000, "length is kept, not recounted");
    let newest = |low: u64, high: u64| {
        edited
            .range_summary(&low..=&high)
            .map(|summary| summary.max_stamp())
    };
    assert_eq!(newest(0, 3_998), Ok(Some(stamp(3))));
    assert_eq!(newest(4_000, 9_998), Ok(Some(stamp(1))));
    assert_eq!(
        tree.summary().max_stamp(),
        Some(stamp(1)),
        "the tree edited from is untouched"
    );
}

#[test]
fn the_later_of_two_edits_to_one_key_wins() {
    let Ok(tree) = Rows::new(HeapNodeStore::new()).edit_batch([
        Edit::Put(1, stamp(1)),
        Edit::Remove(1),
        Edit::Put(2, stamp(2)),
    ]);
    let Ok(tree) = tree.edit_batch([Edit::Remove(2), Edit::Put(2, stamp(5))]);
    assert!(tree.iter().eq([Ok((2, stamp(5)))]));
}

#[test]
fn range_summary_reports_the_newest_stamp_in_range() {
    let Ok(tree) =
        built(5_000).edit_batch([Edit::Put(4_001, stamp(40)), Edit::Put(8_001, stamp(80))]);
    let newest = |low: u64, high: u64| {
        tree.range_summary(&low..=&high)
            .map(|summary| summary.max_stamp())
    };
    assert_eq!(newest(0, 4_000), Ok(Some(stamp(1))));
    assert_eq!(newest(0, 4_001), Ok(Some(stamp(40))));
    assert_eq!(newest(4_002, 8_000), Ok(Some(stamp(1))));
    assert_eq!(newest(4_001, 9_999), Ok(Some(stamp(80))));
    assert_eq!(newest(20_000, 30_000), Ok(None));
}

#[test]
fn a_sparse_prune_refills_every_level_instead_of_burying_underfull_leaves() {
    let Ok(tree) =
        Rows::new(HeapNodeStore::new()).edit_batch((0..33_792).map(|row| Edit::Put(row, stamp(1))));
    let Ok(tree) = tree.edit_batch((0..33_792).filter(|row| row % 1_024 != 0).map(Edit::Remove));
    assert_eq!(tree.len(), 33);
    assert!(tree
        .iter()
        .map(|Ok((key, _))| key)
        .eq((0..33).map(|k| k * 1_024)));
    // 33 entries fill two leaves under one root; a third level needs 512.
    assert_eq!(tree.height(), Ok(2));
    assert_eq!(
        tree.visit(.., |_| true, |_, _| {}),
        Ok(3),
        "a root and two leaves"
    );
}
