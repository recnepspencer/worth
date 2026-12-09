//! Delta maintenance of the closure index on adversarial shapes: cycles,
//! diamonds, parallel edges and refused deltas.

use std::collections::BTreeSet;

use worth_authz::{ClosureDelta, ClosureIndex, Error};

use super::reachability_oracle::{assert_matches_oracle, Edge};
use super::world::principal as node;

fn apply(
    index: &mut ClosureIndex,
    edges: &mut BTreeSet<Edge>,
    add: &[(u64, u64)],
    remove: &[(u64, u64)],
) {
    let mut delta = ClosureDelta::new();
    for &(from, to) in add {
        delta.add(node(from), node(to));
        edges.insert((node(from), node(to)));
    }
    for &(from, to) in remove {
        delta.remove(node(from), node(to));
        edges.remove(&(node(from), node(to)));
    }
    index.apply(&delta).expect("delta applies");
    assert_matches_oracle(index, edges);
}

#[test]
fn revoking_one_diamond_path_keeps_reach_and_revoking_both_ends_it() {
    let mut index = ClosureIndex::new();
    let mut edges = BTreeSet::new();
    apply(
        &mut index,
        &mut edges,
        &[(1, 2), (1, 3), (2, 4), (3, 4), (4, 5)],
        &[],
    );
    assert!(index.reaches(node(1), node(5)));
    apply(&mut index, &mut edges, &[], &[(2, 4)]);
    assert!(
        index.reaches(node(1), node(5)),
        "the second path still carries reach"
    );
    apply(&mut index, &mut edges, &[], &[(3, 4)]);
    assert!(!index.reaches(node(1), node(4)), "no path remains");
    assert!(!index.reaches(node(1), node(5)));
    assert!(index.reaches(node(4), node(5)));
}

#[test]
fn breaking_a_deep_cycle_rederives_every_member() {
    let ring: Vec<(u64, u64)> = (0..200).map(|at| (at, (at + 1) % 200)).collect();
    let mut index = ClosureIndex::new();
    let mut edges = BTreeSet::new();
    apply(&mut index, &mut edges, &ring, &[]);
    assert_eq!(
        index.len(),
        200 * 200,
        "every ring member reaches every member, itself included"
    );
    apply(&mut index, &mut edges, &[], &[(99, 100)]);
    assert!(
        !index.reaches(node(150), node(150)),
        "the ring is now a path"
    );
    assert!(index.reaches(node(100), node(99)));
    apply(&mut index, &mut edges, &[(99, 100)], &[(10, 11)]);
    assert!(index.reaches(node(11), node(10)));
    assert!(!index.reaches(node(10), node(11)));
}

#[test]
fn a_parallel_edge_keeps_reach_until_its_last_occurrence_goes() {
    let mut index = ClosureIndex::from_edges([(node(1), node(2)), (node(1), node(2))]);
    assert_eq!(index.edge_multiplicity(node(1), node(2)), 2);
    let mut once = ClosureDelta::new();
    once.remove(node(1), node(2));
    let update = index.apply(&once).expect("delta applies");
    assert_eq!(update.dropped_edges(), 0);
    assert!(index.reaches(node(1), node(2)));
    let update = index.apply(&once).expect("delta applies");
    assert_eq!(update.dropped_edges(), 1);
    assert!(index.is_empty());
}

#[test]
fn removing_an_absent_edge_refuses_the_whole_delta_unchanged() {
    let mut index = ClosureIndex::from_edges([(node(1), node(2)), (node(2), node(3))]);
    let before: Vec<_> = index.pairs().collect();
    let mut delta = ClosureDelta::new();
    delta
        .add(node(3), node(4))
        .remove(node(1), node(2))
        .remove(node(5), node(6));
    assert_eq!(
        index.apply(&delta).err(),
        Some(Error::UnknownEdge {
            from: node(5),
            to: node(6)
        })
    );
    assert_eq!(index.pairs().collect::<Vec<_>>(), before);
    assert_eq!(index.edge_count(), 2);
}

#[test]
fn an_over_budget_delta_rebuilds_to_the_same_closure_as_rederiving() {
    let mut edges: Vec<(u64, u64)> = (0..120).map(|at| (at, at + 1)).collect();
    edges.extend((0..120).step_by(7).map(|at| (at + 3, at)));
    let pairs: BTreeSet<Edge> = edges.iter().map(|&(a, b)| (node(a), node(b))).collect();
    let base = ClosureIndex::from_edges(pairs.iter().copied());
    let mut delta = ClosureDelta::new();
    delta
        .remove(node(60), node(61))
        .add(node(61), node(0))
        .add(node(200), node(5));
    let mut rederiving = base.clone().with_rederive_budget(usize::MAX);
    let mut rebuilding = base.clone().with_rederive_budget(1);
    let rederived = rederiving.apply(&delta).expect("delta applies");
    let rebuilt = rebuilding.apply(&delta).expect("delta applies");
    assert!(!rederived.rebuilt() && rederived.rederived_sources() > 1);
    assert!(rebuilt.rebuilt());
    assert!(rederiving.pairs().eq(rebuilding.pairs()));
    let mut expected = pairs;
    expected.remove(&(node(60), node(61)));
    expected.extend([(node(61), node(0)), (node(200), node(5))]);
    assert_matches_oracle(&rederiving, &expected);
    assert_eq!(
        base.edge_count(),
        edges.len(),
        "the snapshot taken before the delta is untouched"
    );
}

#[test]
fn a_self_loop_makes_its_node_reach_itself_only_while_present() {
    let mut index = ClosureIndex::new();
    let mut edges = BTreeSet::new();
    apply(&mut index, &mut edges, &[(1, 1), (1, 2)], &[]);
    assert!(index.reaches(node(1), node(1)));
    assert!(!index.reaches(node(2), node(2)));
    apply(&mut index, &mut edges, &[], &[(1, 1)]);
    assert!(!index.reaches(node(1), node(1)));
}
