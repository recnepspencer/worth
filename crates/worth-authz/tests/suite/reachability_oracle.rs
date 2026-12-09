//! The independent oracle closure checks compare against: a breadth-first
//! search from every node over a plain edge set, sharing no code with the
//! index.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use worth_authz::ClosureIndex;
use worth_id::EntityId;

pub type Edge = (EntityId, EntityId);

/// Every `(a, b)` with a path of one or more edges from `a` to `b`.
pub fn transitive_pairs(edges: &BTreeSet<Edge>) -> BTreeSet<Edge> {
    let mut adjacency: BTreeMap<EntityId, Vec<EntityId>> = BTreeMap::new();
    for &(from, to) in edges {
        adjacency.entry(from).or_default().push(to);
    }
    let mut pairs = BTreeSet::new();
    for &source in adjacency.keys() {
        let mut seen = BTreeSet::new();
        let mut queue: VecDeque<EntityId> = adjacency[&source].iter().copied().collect();
        while let Some(node) = queue.pop_front() {
            if seen.insert(node) {
                pairs.insert((source, node));
                queue.extend(adjacency.get(&node).into_iter().flatten().copied());
            }
        }
    }
    pairs
}

/// Asserts `index` holds exactly the oracle closure of `edges`, and that its
/// forward and reverse queries agree with it.
pub fn assert_matches_oracle(index: &ClosureIndex, edges: &BTreeSet<Edge>) {
    let expected = transitive_pairs(edges);
    let actual: BTreeSet<Edge> = index.pairs().collect();
    assert_eq!(actual.len(), expected.len(), "closure size");
    assert!(actual == expected, "closure differs from the oracle");
    assert_eq!(index.edge_count(), edges.len(), "distinct edges");
    for &(from, to) in edges.iter().take(64) {
        let forward: BTreeSet<EntityId> = index.reachable_from(from).collect();
        let expected_forward: BTreeSet<EntityId> = expected
            .iter()
            .filter(|(a, _)| *a == from)
            .map(|(_, b)| *b)
            .collect();
        assert_eq!(forward, expected_forward);
        let backward: BTreeSet<EntityId> = index.reaching(to).collect();
        let expected_backward: BTreeSet<EntityId> = expected
            .iter()
            .filter(|(_, b)| *b == to)
            .map(|(a, _)| *a)
            .collect();
        assert_eq!(backward, expected_backward);
    }
}
