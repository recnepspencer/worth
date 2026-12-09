//! The tree answers what a `BTreeMap` holding the same entries answers.
use std::collections::BTreeMap;

use proptest::prelude::*;
use worth_id::Stamp;
use worth_ptree::{CountAndMaxStamp, Edit, HeapNodeStore, PTree};

use crate::{stamp, Seed};

type Rows = PTree<u32, Stamp, CountAndMaxStamp>;

fn oracle_summary<'a>(rows: impl Iterator<Item = (&'a u32, &'a Stamp)>) -> (u64, Option<Stamp>) {
    rows.fold((0, None), |(count, newest), (_, stamp)| {
        (count + 1, newest.max(Some(*stamp)))
    })
}

fn assert_matches(tree: &Rows, oracle: &BTreeMap<u32, Stamp>) {
    assert_eq!(tree.len(), oracle.len());
    assert!(
        tree.iter()
            .map(|Ok((key, value))| (key, value))
            .eq(oracle.iter().map(|(key, value)| (*key, *value))),
        "entries in key order"
    );
    let whole = tree.summary();
    assert_eq!(
        (whole.count(), whole.max_stamp()),
        oracle_summary(oracle.iter())
    );
    let bits = usize::BITS - tree.len().leading_zeros();
    let Ok(height) = tree.height();
    assert!(
        height <= bits as usize,
        "height {height} for {} rows",
        tree.len()
    );
}

fn assert_ranges(tree: &Rows, oracle: &BTreeMap<u32, Stamp>, seed: &mut Seed, span: u64) {
    for _ in 0..200 {
        let (a, b) = (seed.below(span) as u32, seed.below(span) as u32);
        let (low, high) = (a.min(b), a.max(b));
        let Ok(summary) = tree.range_summary(&low..=&high);
        assert_eq!(
            (summary.count(), summary.max_stamp()),
            oracle_summary(oracle.range(low..=high)),
            "{low}..={high}"
        );
        let mut visited = Vec::new();
        let Ok(_entered) = tree.visit(low..=high, |_| true, |key, _| visited.push(*key));
        assert!(visited
            .iter()
            .eq(oracle.range(low..=high).map(|(key, _)| key)));
    }
    assert_eq!(
        tree.range_summary(&9..=&3).map(|summary| summary.count()),
        Ok(0),
        "an empty range"
    );
}

fn sized(rows: u64) {
    let mut seed = Seed(0x5eed + rows);
    let (mut tree, mut oracle) = (Rows::new(HeapNodeStore::new()), BTreeMap::new());
    for round in 0..8 {
        let edits: Vec<_> = (0..rows / 2)
            .map(|_| {
                let key = seed.below(rows * 2) as u32;
                if seed.below(4) == 0 {
                    Edit::Remove(key)
                } else {
                    Edit::Put(key, stamp(round * rows + seed.below(rows)))
                }
            })
            .collect();
        for edit in &edits {
            match edit {
                Edit::Put(key, value) => oracle.insert(*key, *value),
                Edit::Remove(key) => oracle.remove(key),
            };
        }
        let Ok(edited) = tree.edit_batch(edits);
        tree = edited;
        assert_matches(&tree, &oracle);
        for (key, value) in oracle.iter().take(50) {
            assert_eq!(
                tree.get(key).map(|found| found.map(|value| *value)),
                Ok(Some(*value))
            );
        }
        assert_eq!(
            tree.get(&(rows as u32 * 2 + 1))
                .map(|found| found.is_none()),
            Ok(true)
        );
    }
    assert_ranges(&tree, &oracle, &mut seed, rows * 2);
}

#[test]
fn five_hundred_rows_match_a_full_scan() {
    sized(500);
}

#[test]
fn five_thousand_rows_match_a_full_scan() {
    sized(5_000);
}

#[test]
fn removing_every_entry_leaves_an_empty_tree() {
    let Ok(tree) =
        Rows::new(HeapNodeStore::new()).edit_batch((0..3_000).map(|key| Edit::Put(key, stamp(1))));
    let Ok(tree) = tree.edit_batch((0..3_000).rev().map(Edit::Remove));
    assert!(tree.is_empty());
    assert_eq!((tree.height(), tree.summary().count()), (Ok(0), 0));
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]
    #[test]
    fn any_batches_match_the_oracle_and_leave_snapshots_alone(
        batches in prop::collection::vec(
            prop::collection::vec((0u32..400, prop::option::of(0u64..1_000)), 0..300),
            1..6,
        ),
    ) {
        let (mut tree, mut oracle) = (Rows::new(HeapNodeStore::new()), BTreeMap::new());
        for batch in batches {
            let (before, frozen) = (tree.clone(), oracle.clone());
            let edits: Vec<_> = batch
                .into_iter()
                .map(|(key, value)| match value {
                    Some(seq) => Edit::Put(key, stamp(seq)),
                    None => Edit::Remove(key),
                })
                .collect();
            for edit in &edits {
                match edit {
                    Edit::Put(key, value) => oracle.insert(*key, *value),
                    Edit::Remove(key) => oracle.remove(key),
                };
            }
            let Ok(edited) = tree.edit_batch(edits);
            tree = edited;
            assert_matches(&tree, &oracle);
            assert_matches(&before, &frozen);
        }
        assert_ranges(&tree, &oracle, &mut Seed(7), 400);
    }
}
