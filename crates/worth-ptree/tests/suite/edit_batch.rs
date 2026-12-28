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

#[test]
fn successive_private_stages_copy_each_shared_leaf_once() {
    use std::cell::Cell;
    use std::io::Write;
    use worth_ptree::Count;

    // Exactly 128 full leaves, unchanged widths for this replacement workload.
    // One sentinel per leaf counts copies of its body independently of totals.
    struct Tracked<'a>(u64, &'a Cell<usize>, Option<&'a Cell<usize>>);
    impl Clone for Tracked<'_> {
        fn clone(&self) -> Self {
            self.1.set(self.1.get() + 1);
            if let Some(count) = self.2 {
                count.set(count.get() + 1);
            }
            Self(self.0, self.1, self.2)
        }
    }
    let copies = Cell::new(0);
    let leaves = Cell::new(0);
    let value = |key: u64, v| Tracked(v, &copies, key.is_multiple_of(32).then_some(&leaves));
    let Ok(opening) =
        PTree::<_, _, Count>::default().edit_batch((0..4096).map(|k| Edit::Put(k, value(k, 0))));
    let bytes = |tree: &PTree<u64, Tracked<'_>, Count>| {
        tree.iter()
            .flat_map(|Ok((k, v))| k.to_le_bytes().into_iter().chain(v.0.to_le_bytes()))
            .collect::<Vec<_>>()
    };
    let before = bytes(&opening);
    for stride in [1, 2053] {
        let keys = (0..4096).map(|k| k * stride % 4096);
        let mut reference = opening.clone();
        copies.set(0);
        leaves.set(0);
        for key in keys.clone() {
            let Ok(next) = reference.insert(key, value(key, key + 1));
            reference = next;
        }
        let separate = copies.replace(0);
        let paths = leaves.replace(0);
        let mut draft = opening.clone();
        for key in keys {
            let Ok(next) = draft.edit_owned([Edit::Put(key, value(key, key + 1))]);
            draft = next;
        }
        let owned = copies.get();
        let private = leaves.get();
        assert_eq!((paths, private), (4096, 128));
        assert!(private * 5 <= paths);
        writeln!(
            std::io::stdout(),
            "stride={stride} leaf copies separate={paths} owned={private}"
        )
        .unwrap();
        writeln!(
            std::io::stdout(),
            "stride={stride} leaf value clones separate={separate} owned={owned}"
        )
        .unwrap();
        assert_eq!(owned, opening.len());
        assert!(owned * 5 <= separate);
        assert_eq!(bytes(&draft), bytes(&reference));
        assert_eq!(draft.summary(), reference.summary());
        assert_eq!(draft.height(), reference.height());
        drop(draft);
        assert_eq!(bytes(&opening), before);
    }
}
