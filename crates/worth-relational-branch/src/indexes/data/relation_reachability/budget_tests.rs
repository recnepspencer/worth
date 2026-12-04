//! An over-budget closure charges its commits no more than its declared
//! budget: a commit that moves no edge does no closure work, and one that
//! moves an edge stops its cold build at the first vertex past a limit, so
//! its work is the same at any graph size.
use super::closure::{ClosureWork, ReachabilityCapacity};
use super::{ReachabilityEdges, ReachabilityOverBudget, RelationReachabilityIndex};
use crate::identity::data::{EntityId, RelationId};
use worth_foundational::facade::PartitionId;

const CAPACITY: ReachabilityCapacity = ReachabilityCapacity {
    maximum_depth: 4,
    maximum_pairs: 100,
};

fn entity(slot: u64) -> EntityId {
    EntityId::new(PartitionId(0), slot, 1)
}

fn relation(slot: u64) -> RelationId {
    RelationId::new(PartitionId(0), slot, 1)
}

/// The closure work one commit charges.
fn steps_of(
    index: &mut RelationReachabilityIndex,
    moves: &[(RelationId, Option<(EntityId, EntityId)>)],
) -> u64 {
    let mut steps = 0;
    let mut meter = |work: ClosureWork| {
        steps += work.steps;
        Ok::<(), ()>(())
    };
    index
        .apply_relations(moves, CAPACITY, &mut meter, None)
        .expect("a counting meter never stops");
    steps
}

#[test]
fn an_over_budget_closure_charges_its_commits_no_more_than_its_budget() {
    let mut charged = Vec::new();
    for length in [100_u64, 1_000, 10_000] {
        let mut edges = ReachabilityEdges::default();
        for hop in 0..length {
            edges.set(relation(hop), Some((entity(hop), entity(hop + 1))));
        }
        let mut free = |_| Ok::<(), ()>(());
        let mut chain = RelationReachabilityIndex::from_edges(edges, CAPACITY, &mut free)
            .expect("a free build completes");
        assert_eq!(
            chain.over_budget(),
            Some(ReachabilityOverBudget::Depth { maximum_depth: 4 })
        );
        assert_eq!(
            steps_of(&mut chain, &[]),
            0,
            "an empty commit does no closure work"
        );
        // Cutting the far end leaves the chain over budget.
        let cut = steps_of(&mut chain, &[(relation(length - 1), None)]);
        assert!(chain.over_budget().is_some());
        charged.push(cut);
    }
    assert!(
        charged.windows(2).all(|pair| pair[0] == pair[1]),
        "the same work at 100, 1,000 and 10,000 edges: {charged:?}"
    );
    assert!(
        charged[0] <= 16,
        "bounded by the declared depth: {charged:?}"
    );
}

/// The pair ceiling bounds the work the same way: a star whose centre
/// reaches more than `max_pairs` leaves stops one pair past the ceiling.
#[test]
fn a_closure_past_its_pairs_charges_the_same_at_any_size() {
    let mut charged = Vec::new();
    for leaves in [200_u64, 2_000, 20_000] {
        let mut edges = ReachabilityEdges::default();
        for leaf in 1..=leaves {
            edges.set(relation(leaf), Some((entity(0), entity(leaf))));
        }
        let mut free = |_| Ok::<(), ()>(());
        let mut star = RelationReachabilityIndex::from_edges(edges, CAPACITY, &mut free)
            .expect("a free build completes");
        assert_eq!(
            star.over_budget(),
            Some(ReachabilityOverBudget::Pairs { maximum_pairs: 100 })
        );
        charged.push(steps_of(&mut star, &[(relation(leaves), None)]));
    }
    assert!(
        charged.windows(2).all(|pair| pair[0] == pair[1]),
        "the same work at 200, 2,000 and 20,000 leaves: {charged:?}"
    );
}
