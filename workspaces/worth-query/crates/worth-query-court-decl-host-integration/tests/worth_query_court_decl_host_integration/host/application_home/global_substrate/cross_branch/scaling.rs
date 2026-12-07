//! The cross-branch heads every installed projection runs on: a single-entity
//! edit costs the same whatever the number of live branches or entities, maps
//! exactly one entity, and a fork costs the same whatever it inherits.
//!
//! Allocation counts are exact on this court binary's tracking allocator and
//! do not depend on the build profile.
use worth_foundational::facade::{EntityId, PartitionId};
use worth_query_testkit_host::facade::host::commit_cost::{measure_allocations, AllocDelta};
use worth_runtime_world::facade::{CrossBranchHeads, HeadMove};

type Heads = CrossBranchHeads<u32, u64, u64, u32>;

const EDITS: u64 = 8;

fn entity(slot: u64) -> EntityId {
    EntityId::new(PartitionId::main(), slot, 0)
}

/// `branches` live branches selecting one head of `entities` entities, each
/// contributing to its own key.
fn populated(branches: u32, entities: u64) -> Heads {
    let mut heads = Heads::default();
    let root = heads.plan(HeadMove::Root { branch: 0, head: 0 }).unwrap();
    heads.install(root).unwrap();
    let deltas = (0..entities).map(|slot| (entity(slot), slot));
    let seeded = heads
        .plan_commit(&0, Some(1), deltas, |_, key| Some((*key, 1)))
        .unwrap();
    heads.install(seeded).unwrap();
    for branch in 1..branches {
        let fork = heads
            .plan(HeadMove::Fork {
                parent: 0,
                branch,
                inherits: 1,
                head: 1_000 + u64::from(branch),
            })
            .unwrap();
        heads.install(fork).unwrap();
    }
    heads
}

/// Edits one entity on each of `EDITS` branches, returning the allocations of
/// all edits and how many entities were mapped.
fn single_entity_edits(heads: &mut Heads) -> (AllocDelta, usize) {
    let mut mapped = 0;
    let mut total = AllocDelta::default();
    for edit in 0..EDITS {
        let branch = edit as u32;
        let ((), delta) = measure_allocations(|| {
            let plan = heads
                .plan_commit(
                    &branch,
                    Some(100 + edit),
                    [(entity(edit), 1_000_000 + edit)],
                    |_, key| {
                        mapped += 1;
                        Some((*key, 1))
                    },
                )
                .unwrap();
            heads.install(plan).unwrap();
        });
        total.alloc_count += delta.alloc_count;
        total.alloc_bytes += delta.alloc_bytes;
    }
    (total, mapped)
}

fn assert_growth_at_most(small: AllocDelta, large: AllocDelta, axis: &str) {
    for (name, small, large) in [
        ("count", small.alloc_count, large.alloc_count),
        ("bytes", small.alloc_bytes, large.alloc_bytes),
    ] {
        assert!(small > 0, "{axis}: the edit allocates its successor path");
        assert!(
            large * 10 <= small * 11,
            "{axis}: allocation {name} grew from {small} to {large}"
        );
    }
}

#[test]
fn a_single_entity_edit_costs_the_same_with_ten_or_a_hundred_live_branches() {
    let (small, small_mapped) = single_entity_edits(&mut populated(10, 200));
    let (large, large_mapped) = single_entity_edits(&mut populated(100, 200));
    assert_eq!(
        (small_mapped, large_mapped),
        (EDITS as usize, EDITS as usize)
    );
    assert_growth_at_most(small, large, "live branches");
}

#[test]
fn a_single_entity_edit_costs_the_same_with_two_hundred_or_two_thousand_entities() {
    let (small, small_mapped) = single_entity_edits(&mut populated(10, 200));
    let (large, large_mapped) = single_entity_edits(&mut populated(10, 2_000));
    assert_eq!(
        (small_mapped, large_mapped),
        (EDITS as usize, EDITS as usize)
    );
    assert_growth_at_most(small, large, "entities per branch");
}

/// Forks `forks` branches from the seeded head, returning the allocations of
/// the first and the last fork.
fn fork_costs(inherited: u64, forks: u32) -> (AllocDelta, AllocDelta) {
    let mut heads = populated(1, inherited);
    let mut costs = Vec::new();
    for branch in 1..=forks {
        let (published, delta) = measure_allocations(|| {
            let plan = heads
                .plan(HeadMove::Fork {
                    parent: 0,
                    branch,
                    inherits: 1,
                    head: 1_000 + u64::from(branch),
                })
                .unwrap();
            let published = plan.reachability().len();
            heads.install(plan).unwrap();
            published
        });
        assert_eq!(published, 1, "a fork publishes its own head's branch count");
        costs.push(delta);
    }
    assert_eq!(heads.reachability().referenced_by(&0), forks as usize + 1);
    (costs[0], costs[costs.len() - 1])
}

#[test]
fn a_fork_costs_the_same_whatever_it_inherits_for_the_first_or_hundredth_fork() {
    let (few_first, few_last) = fork_costs(10, 100);
    let (many_first, many_last) = fork_costs(10_000, 100);
    assert_eq!(
        few_first, many_first,
        "the first fork ignores inherited keys"
    );
    assert_eq!(
        few_last, many_last,
        "the hundredth fork ignores inherited keys"
    );
    assert_growth_at_most(few_first, few_last, "forks");
}
