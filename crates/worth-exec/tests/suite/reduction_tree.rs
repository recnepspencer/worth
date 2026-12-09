//! A reduction tree's answer is a function of its partitions alone: any
//! edit order, a bulk build and every policy reduce to the same bits, and an
//! edit re-reduces one path, stopping where the bytes stay the same.
use worth_exec::{
    CancellationToken, CanonicalBytes, ChargedBytes, Error, ExecutionBudget, PartitionId, Reduce,
    ReductionTree, Work,
};

use crate::policies;

/// A floating-point sum: not associative, so the parenthesization shows.
#[derive(Clone, Debug)]
struct Sum(f64);

impl CanonicalBytes for Sum {
    fn write_canonical(&self, out: &mut Vec<u8>) {
        self.0.write_canonical(out);
    }
}

impl Reduce<f64> for Sum {
    fn lift(value: &f64) -> Self {
        Self(*value)
    }
    fn combine(left: &Self, right: &Self) -> Self {
        Self(left.0 + right.0)
    }
}

#[derive(Clone, Debug)]
struct Max(u64);

impl CanonicalBytes for Max {
    fn write_canonical(&self, out: &mut Vec<u8>) {
        self.0.write_canonical(out);
    }
}

impl Reduce<u64> for Max {
    fn lift(value: &u64) -> Self {
        Self(*value)
    }
    fn combine(left: &Self, right: &Self) -> Self {
        Self(left.0.max(right.0))
    }
}

type Sums = ReductionTree<PartitionId, f64, Sum>;

fn unlimited() -> Work {
    Work::new(
        policies()[0],
        ExecutionBudget::UNLIMITED,
        CancellationToken::never(),
    )
}

fn entries(count: u64) -> Vec<(PartitionId, f64)> {
    (0..count)
        .map(|at| {
            (
                PartitionId::new(at * 3),
                1.0 / (at as f64 + 1.0) * if at % 2 == 0 { 1e8 } else { -1.0 },
            )
        })
        .collect()
}

fn inserted(order: &[(PartitionId, f64)]) -> Sums {
    let (work, mut tree) = (unlimited(), Sums::new());
    for &(key, value) in order {
        tree.insert(&work, key, value).unwrap();
    }
    tree
}

fn bits(tree: &Sums) -> u64 {
    tree.value().expect("a non-empty tree").0.to_bits()
}

#[test]
fn every_insertion_order_and_policy_reduces_to_the_same_bits() {
    let sorted = entries(300);
    let reversed: Vec<_> = sorted.iter().rev().copied().collect();
    let mut shuffled = sorted.clone();
    shuffled.sort_by_key(|(key, _)| key.get().wrapping_mul(0x9e37_79b9_7f4a_7c15));
    let expected = bits(&inserted(&sorted));
    assert_eq!(bits(&inserted(&reversed)), expected);
    assert_eq!(bits(&inserted(&shuffled)), expected);
    for policy in policies() {
        let work = Work::new(
            policy,
            ExecutionBudget::UNLIMITED,
            CancellationToken::never(),
        );
        assert_eq!(
            bits(&Sums::build(&work, shuffled.clone()).unwrap()),
            expected,
            "{policy:?}"
        );
    }
    let left_fold = sorted.iter().fold(0.0, |sum, (_, value)| sum + value);
    let right_fold = sorted.iter().rev().fold(0.0, |sum, (_, value)| value + sum);
    assert_ne!(
        left_fold.to_bits(),
        right_fold.to_bits(),
        "the data is order-sensitive"
    );
}

#[test]
fn removing_partitions_matches_a_tree_built_without_them() {
    let all = entries(200);
    let (work, mut tree) = (unlimited(), inserted(&all));
    for (key, value) in all.iter().step_by(2) {
        assert_eq!(tree.remove(&work, key).unwrap().previous(), Some(value));
    }
    let kept: Vec<_> = all.iter().skip(1).step_by(2).copied().collect();
    assert_eq!(tree.len(), kept.len());
    assert_eq!(bits(&tree), bits(&Sums::build(&work, kept).unwrap()));
    assert_eq!(tree.get(&all[0].0), None);
    assert_eq!(tree.get(&all[1].0), Some(&all[1].1));
}

#[test]
fn an_update_below_the_maximum_cuts_off_after_a_few_nodes() {
    let partitions = 4_096u64;
    let mut tree: ReductionTree<PartitionId, u64, Max> = ReductionTree::new();
    let work = unlimited();
    for at in 0..partitions {
        tree.insert(&work, PartitionId::new(at), at % 1_000)
            .unwrap();
    }
    let quiet = unlimited();
    let edited = tree.update(&quiet, PartitionId::new(17), 18).unwrap();
    assert!(!edited.changed(), "the maximum stayed 999");
    assert_eq!(edited.previous(), Some(&17));
    let charged = quiet.ledger().work_units();
    assert!((1..=8).contains(&charged), "{charged} nodes re-reduced");
    let loud = unlimited();
    assert!(tree
        .update(&loud, PartitionId::new(17), 5_000)
        .unwrap()
        .changed());
    assert!(
        loud.ledger().work_units() <= 64,
        "one path of a {partitions}-node treap"
    );
    assert_eq!(tree.value().map(|max| max.0), Some(5_000));
}

#[test]
fn negative_zero_replacing_zero_is_a_change_by_canonical_bytes() {
    let (work, mut tree) = (unlimited(), Sums::new());
    tree.insert(&work, PartitionId::new(1), 0.0).unwrap();
    let flipped = tree.update(&work, PartitionId::new(1), -0.0).unwrap();
    assert!(flipped.changed(), "0.0 == -0.0, but their bytes differ");
    assert_eq!(bits(&tree), (-0.0f64).to_bits());
    assert!(!tree
        .update(&work, PartitionId::new(1), -0.0)
        .unwrap()
        .changed());
}

#[test]
fn edits_of_an_absent_partition_change_nothing() {
    let (work, mut tree) = (unlimited(), inserted(&entries(10)));
    let before = bits(&tree);
    let absent = PartitionId::new(1);
    for edited in [tree.update(&work, absent, 9.0), tree.remove(&work, &absent)] {
        let edited = edited.unwrap();
        assert!(!edited.changed() && edited.previous().is_none());
    }
    assert_eq!((bits(&tree), tree.len()), (before, 10));
}

#[test]
fn a_refused_edit_leaves_the_tree_as_it_was() {
    let mut tree = inserted(&entries(64));
    let before = (bits(&tree), tree.len());
    let broke = Work::new(
        policies()[0],
        ExecutionBudget::new(Some(2), None),
        CancellationToken::never(),
    );
    let refused = tree.insert(&broke, PartitionId::new(1), 1e300);
    assert_eq!(refused, Err(Error::WorkCeilingReached { ceiling: 2 }));
    assert_eq!((bits(&tree), tree.len()), before);
    let mut versions = vec![tree.clone()];
    tree.insert(&unlimited(), PartitionId::new(1), 1e300)
        .unwrap();
    versions.push(tree);
    assert_ne!(
        bits(&versions[0]),
        bits(&versions[1]),
        "an older version keeps its answer"
    );
}

#[test]
fn a_bulk_build_keeps_one_ledger_under_every_policy_with_a_short_span() {
    let all = entries(20_000);
    let run = |policy| {
        let work = Work::new(
            policy,
            ExecutionBudget::UNLIMITED,
            CancellationToken::never(),
        );
        let tree = Sums::build(&work, all.clone()).unwrap();
        (bits(&tree), work.ledger())
    };
    let serial = run(policies()[0]);
    assert_eq!(serial.1.work_units(), 20_000, "one unit per node");
    assert!(
        serial.1.span_units() * 10 < serial.1.work_units(),
        "span {}",
        serial.1.span_units()
    );
    assert_eq!(serial.1.charged_bytes(), ChargedBytes::ZERO);
    for policy in policies() {
        assert_eq!(run(policy), serial, "{policy:?}");
    }
}
