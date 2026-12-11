//! A reduction tree's prefix lists its least keys in order whatever edits
//! built it, and the density rule decides when a batch of edits is
//! applied one by one and when the tree is rebuilt.
use std::collections::BTreeMap;

use worth_exec::{
    CancellationToken, CanonicalBytes, DensityAdaptive, ExecutionBudget, PartitionId, Reduce,
    ReductionTree, Work,
};

use crate::policies;

#[derive(Clone, Debug)]
struct Count(u64);

impl CanonicalBytes for Count {
    fn write_canonical(&self, out: &mut Vec<u8>) {
        self.0.write_canonical(out);
    }
}

impl Reduce<u64> for Count {
    fn lift(_: &u64) -> Self {
        Self(1)
    }
    fn combine(left: &Self, right: &Self) -> Self {
        Self(left.0 + right.0)
    }
}

fn work() -> Work {
    Work::new(
        policies()[0],
        ExecutionBudget::UNLIMITED,
        CancellationToken::never(),
    )
}

/// The first `limit` entries of `model`, as a prefix lists them.
fn least(model: &BTreeMap<u64, u64>, limit: usize) -> Vec<(u64, u64)> {
    model.iter().take(limit).map(|(k, v)| (*k, *v)).collect()
}

fn listed(tree: &ReductionTree<PartitionId, u64, Count>, limit: usize) -> Vec<(u64, u64)> {
    (tree.prefix(limit).into_iter())
        .map(|(key, value)| (key.get(), *value))
        .collect()
}

#[test]
fn a_prefix_lists_the_least_keys_in_order_after_any_edits() {
    let work = work();
    let mut model = BTreeMap::new();
    let mut tree = ReductionTree::build(
        &work,
        (0..200)
            .map(|at| {
                model.insert(at * 7 % 1000, at);
                (PartitionId::new(at * 7 % 1000), at)
            })
            .collect(),
    )
    .unwrap();
    let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
    for step in 0..400_u64 {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        let key = (seed >> 33) % 1000;
        if step % 3 == 0 {
            model.remove(&key);
            tree.remove(&work, &PartitionId::new(key)).unwrap();
        } else {
            model.insert(key, step);
            tree.insert(&work, PartitionId::new(key), step).unwrap();
        }
        for limit in [0, 1, 5, 37, model.len(), model.len() + 3] {
            assert_eq!(listed(&tree, limit), least(&model, limit), "step {step}");
        }
    }
}

#[test]
fn an_empty_tree_has_an_empty_prefix() {
    let tree: ReductionTree<PartitionId, u64, Count> = ReductionTree::new();
    assert!(tree.prefix(10).is_empty());
}

#[test]
fn a_batch_is_applied_one_by_one_only_while_sparse() {
    for total in [0_usize, 1, 3, 4, 7, 8, 100, 16_383, 16_384, 16_388, 1 << 20] {
        for edits in [0_usize, 1, 2, 24, 25, 26, 4095, 4096, 4097] {
            let sparse = edits * 4 <= total && edits <= 4096;
            assert_eq!(
                edits <= DensityAdaptive::budget(total),
                sparse,
                "{edits} edits over {total} partitions"
            );
        }
    }
    assert_eq!(
        DensityAdaptive::budget(0),
        0,
        "an empty tree always rebuilds"
    );
}
