//! A structural diff reports exactly the entries that differ, in key order,
//! skipping every subtree the two trees share without loading it.
use std::collections::BTreeMap;

use worth_ptree::{Count, Edit, HeapNodeStore, PTree};

use crate::paged_store::PageStore;
use crate::{Paged, Seed};

type Rows = PTree<u64, u64, Count>;
type Change = (u64, Option<u64>, Option<u64>);

const TREE_DIFF: &str = include_str!("../../../../proofs/lean/relational/TreeDiff.lean");

fn changes<N>(
    before: &PTree<u64, u64, Count, N>,
    after: &PTree<u64, u64, Count, N>,
) -> (Vec<Change>, usize)
where
    N: worth_ptree::NodeStore<u64, u64, Count>,
    N::Handle: PartialEq,
    N::Error: std::fmt::Debug,
{
    let mut found = Vec::new();
    let entered = before
        .diff(after, |key, old, new| {
            found.push((*key, old.copied(), new.copied()));
            Ok(())
        })
        .expect("diff");
    (found, entered)
}

fn oracle(before: &BTreeMap<u64, u64>, after: &BTreeMap<u64, u64>) -> Vec<Change> {
    let mut keys: Vec<u64> = before.keys().chain(after.keys()).copied().collect();
    keys.sort_unstable();
    keys.dedup();
    keys.into_iter()
        .map(|key| (key, before.get(&key).copied(), after.get(&key).copied()))
        .filter(|(_, old, new)| old != new)
        .collect()
}

fn random_edits(seed: &mut Seed, span: u64, count: usize) -> Vec<Edit<u64, u64>> {
    (0..count)
        .map(|_| match seed.below(3) {
            0 => Edit::Remove(seed.below(span)),
            _ => Edit::Put(seed.below(span), seed.below(4)),
        })
        .collect()
}

fn applied(map: &BTreeMap<u64, u64>, edits: &[Edit<u64, u64>]) -> BTreeMap<u64, u64> {
    let mut map = map.clone();
    for edit in edits {
        match edit {
            Edit::Put(key, value) => map.insert(*key, *value),
            Edit::Remove(key) => map.remove(key),
        };
    }
    map
}

#[test]
fn a_diff_reports_exactly_the_changed_entries_in_key_order() {
    let mut seed = Seed(0x5eed_d1ff);
    for round in 0..60 {
        let span = 50 + 40 * round;
        let start = random_edits(&mut seed, span, (span as usize) * 2);
        let map = applied(&BTreeMap::new(), &start);
        let Ok(tree) = Rows::new(HeapNodeStore::new()).edit_batch(start);
        for _ in 0..5 {
            let count = 1 + seed.below(30) as usize;
            let edits = random_edits(&mut seed, span + 20, count);
            let later = applied(&map, &edits);
            let Ok(edited) = tree.edit_batch(edits);
            assert_eq!(changes(&tree, &edited).0, oracle(&map, &later), "forward");
            assert_eq!(changes(&edited, &tree).0, oracle(&later, &map), "backward");
        }
        assert_eq!(
            changes(&tree, &tree.clone()),
            (Vec::new(), 0),
            "a clone shares its root"
        );
    }
}

#[test]
fn a_refused_diff_stops_before_visiting_another_key() {
    use crate::paged_store::Fault;
    let empty = Paged::<u64, u64, Count>::new(PageStore::default());
    let after = empty.edit_batch((0..100).map(|k| Edit::Put(k, k))).unwrap();
    let mut visited = Vec::new();
    let result = empty.diff(&after, |key, _, _| {
        visited.push(*key);
        Err(Fault::Injected)
    });
    assert_eq!(result, Err(Fault::Injected));
    assert_eq!(visited, [0]);
}

#[test]
fn a_diff_skips_shared_cold_subtrees_without_loading_them() {
    let store = PageStore::<u64, u64, Count>::default();
    let built = Paged::<u64, u64, Count>::new(store.clone())
        .edit_batch((0..20_000).map(|key| Edit::Put(key, key)))
        .expect("build");
    let flushed = built.flush().expect("flush");
    let edited = flushed
        .edit_batch([Edit::Put(7_777, 0), Edit::Remove(15_000)])
        .expect("edit");
    let loads = store.counts().loads;
    let (found, entered) = changes(&flushed, &edited);
    assert_eq!(
        found,
        vec![(7_777, Some(7_777), Some(0)), (15_000, Some(15_000), None)]
    );
    let height = flushed.height().expect("height");
    assert!(
        entered <= 2 * 2 * (height + 1) * 2,
        "two changed keys entered {entered} nodes of a {height}-high tree"
    );
    assert!(
        store.counts().loads - loads <= entered as u64,
        "only entered nodes load"
    );
}

#[test]
fn a_diff_of_two_unrelated_trees_still_reports_every_difference() {
    let before: BTreeMap<u64, u64> = (0..500).map(|key| (key * 3, key)).collect();
    let after: BTreeMap<u64, u64> = (0..500).map(|key| (key * 2, key % 7)).collect();
    let Ok(left) = Rows::new(HeapNodeStore::new())
        .edit_batch(before.iter().map(|(key, value)| Edit::Put(*key, *value)));
    let Ok(right) = Rows::new(HeapNodeStore::new())
        .edit_batch(after.iter().map(|(key, value)| Edit::Put(*key, *value)));
    assert_eq!(changes(&left, &right).0, oracle(&before, &after));
    let empty = Rows::new(HeapNodeStore::new());
    assert_eq!(changes(&empty, &right).0, oracle(&BTreeMap::new(), &after));
    assert_eq!(changes(&left, &empty).0, oracle(&before, &BTreeMap::new()));
}

/// The numbers of the array the Lean file defines as `name`.
fn lean_vector(lean: &str, name: &str) -> Vec<u64> {
    let start = lean.find(&format!("def {name} ")).expect("the vector");
    let open = start + lean[start..].find('[').expect("a list") + 1;
    let close = open + lean[open..].find(']').expect("a closed list");
    lean[open..close]
        .split(',')
        .map(|n| n.trim().parse().expect("a decimal number"))
        .collect()
}

fn decoded(encoded: u64) -> Option<u64> {
    encoded.checked_sub(1)
}

#[test]
fn the_structural_diff_matches_the_lean_tree_diff_vector() {
    let vector = lean_vector(TREE_DIFF, "diffVector");
    assert_eq!(vector.len() % 7, 0);
    let Ok(base) =
        Rows::new(HeapNodeStore::new()).edit_batch((0..32).map(|key| Edit::Put(key, key)));
    for row in vector.chunks(7) {
        let [op, key, value, count, at, old, new] = row else {
            unreachable!("rows are seven wide")
        };
        let edit = match op {
            0 => Edit::Put(*key, *value),
            _ => Edit::Remove(*key),
        };
        let Ok(edited) = base.edit_batch([edit]);
        let expected = match count {
            0 => Vec::new(),
            _ => vec![(*at, decoded(*old), decoded(*new))],
        };
        assert_eq!(changes(&base, &edited).0, expected, "row {row:?}");
    }
}

#[test]
fn matching_child_numbers_in_distinct_stores_do_not_skip_entries() {
    let build = |value| {
        Paged::<u64, u64, Count>::new(PageStore::default())
            .edit_batch((0..256).map(|k| Edit::Put(k, if k == 0 { value } else { k })))
            .unwrap()
            .flush()
            .unwrap()
    };
    let left = build(1);
    let right = build(2);
    assert_eq!(left.root_handle(), right.root_handle());
    assert!(left.shares_root(&left.clone()));
    assert!(!left.shares_root(&right));
    // Give the second root a distinct page while keeping its first child.
    let edited = right.insert(255, 256).unwrap().flush().unwrap();
    assert_ne!(left.root_handle(), edited.root_handle());
    assert_eq!(
        changes(&left, &edited).0,
        [(0, Some(1), Some(2)), (255, Some(255), Some(256))]
    );
}

#[test]
fn scoped_diff_skips_unrelated_subtrees_across_different_tree_heights() {
    let build = |size| {
        let Ok(tree) =
            Rows::new(HeapNodeStore::new()).edit_batch((0..size).map(|key| Edit::Put(key, size)));
        tree
    };
    let (small, large) = (build(50), build(20_000));
    for (a, b) in [(&small, &large), (&large, &small)] {
        let mut found = Vec::new();
        let Ok(entered) = a.diff_intersecting(
            b,
            |&lo, hi| {
                [0..=0, 47..=52, 19_999..=19_999]
                    .iter()
                    .any(|range| lo <= *range.end() && hi.is_none_or(|k| k >= range.start()))
            },
            |key, _, _| {
                found.push(*key);
                Ok(())
            },
        );
        assert_eq!(found, [0, 47, 48, 49, 50, 51, 52, 19_999]);
        assert!(entered < changes(a, b).1 / 2);
    }
}
