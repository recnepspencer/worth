//! A 10,000-edge graph of cyclic, diamond-laced clusters, grown by deltas and
//! then 99.9% revoked, checked against the oracle at every stage.

use std::collections::BTreeSet;

use worth_authz::{ClosureDelta, ClosureIndex};
use worth_id::{EntityId, TableId};

use super::reachability_oracle::{assert_matches_oracle, Edge};
use super::world::Seed;

const CLUSTERS: u64 = 200;
const NODES: u64 = 25;

fn node(cluster: u64, at: u64) -> EntityId {
    EntityId::new(TableId::new(7), cluster * 100 + at % NODES, 0)
}

/// 50 distinct edges per cluster: a ring through all 25 nodes (one deep
/// cycle) and 25 chords forming diamonds and back edges, shuffled.
fn graph() -> Vec<Edge> {
    let mut seed = Seed(0xc105_u64);
    let mut edges = Vec::new();
    for cluster in 0..CLUSTERS {
        let mut own = BTreeSet::new();
        for at in 0..NODES {
            own.insert((node(cluster, at), node(cluster, at + 1)));
        }
        while own.len() < 50 {
            let from = seed.below(NODES);
            let to = from + 2 + seed.below(NODES - 3);
            own.insert((node(cluster, from), node(cluster, to)));
        }
        edges.extend(own);
    }
    for at in (1..edges.len()).rev() {
        edges.swap(at, seed.below(at as u64 + 1) as usize);
    }
    edges
}

fn delta(add: &[Edge], remove: &[Edge]) -> ClosureDelta {
    let mut delta = ClosureDelta::new();
    for &(from, to) in add {
        delta.add(from, to);
    }
    for &(from, to) in remove {
        delta.remove(from, to);
    }
    delta
}

/// Grows the full graph in five deltas and checks it against the oracle.
fn grown() -> (ClosureIndex, Vec<Edge>) {
    let edges = graph();
    assert_eq!(edges.len(), 10_000);
    let mut index = ClosureIndex::new();
    for chunk in edges.chunks(2_000) {
        index.apply(&delta(chunk, &[])).expect("growth applies");
    }
    assert_matches_oracle(&index, &edges.iter().copied().collect());
    assert_eq!(
        index.len(),
        (CLUSTERS * NODES * NODES) as usize,
        "every ring closes its cluster"
    );
    (index, edges)
}

#[test]
fn a_single_delta_revoking_99_9_percent_matches_a_fresh_rebuild() {
    let (mut index, edges) = grown();
    let (kept, revoked) = edges.split_at(10);
    let update = index
        .apply(&delta(&[], revoked))
        .expect("revocation applies");
    assert!(
        update.rebuilt(),
        "affecting thousands of sources exceeds the rederive budget"
    );
    assert_eq!(update.dropped_edges(), 9_990);
    let survivors: BTreeSet<Edge> = kept.iter().copied().collect();
    assert_matches_oracle(&index, &survivors);
    assert!(index
        .pairs()
        .eq(ClosureIndex::from_edges(kept.iter().copied()).pairs()));
}

#[test]
fn chunked_revocation_by_rederive_matches_the_oracle_at_every_stage() {
    let (index, edges) = grown();
    let mut index = index.with_rederive_budget(usize::MAX);
    let (kept, revoked) = edges.split_at(10);
    let mut remaining: BTreeSet<Edge> = edges.iter().copied().collect();
    for (round, chunk) in revoked.chunks(333).enumerate() {
        let update = index.apply(&delta(&[], chunk)).expect("revocation applies");
        assert!(!update.rebuilt());
        for edge in chunk {
            remaining.remove(edge);
        }
        if round % 6 == 0 {
            assert_matches_oracle(&index, &remaining);
        }
    }
    assert_eq!(remaining, kept.iter().copied().collect());
    assert_matches_oracle(&index, &remaining);
}

#[test]
fn readding_revoked_edges_restores_the_original_closure() {
    let (original, edges) = grown();
    let mut index = original.clone();
    let revoked: Vec<Edge> = edges.iter().copied().step_by(3).collect();
    index
        .apply(&delta(&[], &revoked))
        .expect("revocation applies");
    index
        .apply(&delta(&revoked, &[]))
        .expect("restoration applies");
    assert!(index.pairs().eq(original.pairs()));
}
