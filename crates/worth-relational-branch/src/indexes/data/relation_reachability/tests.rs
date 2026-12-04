//! Incremental closure maintenance equals a fresh rebuild after every edit,
//! on seeded random graphs with cycles, self loops and parallel relations.
//!
//! `WORTH_REACHABILITY_TRACE=<path>` writes every applied transition as
//! NDJSON for the Lean model's executable conformance check
//! (`proofs/lean/reachability_closure`, `lake exe conformance <path>`).
use super::closure::{ClosureWork, ReachabilityCapacity, ReachabilityClosureStop};
use super::RelationReachabilityIndex;
use crate::identity::data::{EntityId, RelationId};
use std::io::Write as _;
use worth_foundational::facade::PartitionId;

const UNBOUNDED: ReachabilityCapacity = ReachabilityCapacity {
    maximum_depth: u32::MAX,
    maximum_pairs: u64::MAX,
};

fn entity(slot: u64) -> EntityId {
    EntityId::new(PartitionId(0), slot, 1)
}

fn relation(slot: u64) -> RelationId {
    RelationId::new(PartitionId(0), slot, 1)
}

fn free(_: ClosureWork) -> Result<(), ()> {
    Ok(())
}

fn rebuilt(index: &RelationReachabilityIndex) -> RelationReachabilityIndex {
    let mut fresh = RelationReachabilityIndex {
        edges: index.edges.clone(),
        ..RelationReachabilityIndex::default()
    };
    fresh
        .rederive_all(UNBOUNDED, &mut free)
        .expect("an unbounded rebuild completes");
    fresh
}

/// xorshift64*: deterministic, dependency-free case generation.
struct Seeded(u64);
impl Seeded {
    fn below(&mut self, bound: u64) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d) % bound
    }
}

struct Trace(Option<std::fs::File>, u64);
impl Trace {
    fn open() -> Self {
        let file = std::env::var_os("WORTH_REACHABILITY_TRACE")
            .map(|path| std::fs::File::create(path).expect("trace file opens"));
        Self(file, 0)
    }

    fn record(
        &mut self,
        before: &RelationReachabilityIndex,
        after: &RelationReachabilityIndex,
        operation: (&str, u64, u64),
    ) {
        let Some(file) = self.0.as_mut() else {
            return;
        };
        let edges: Vec<String> = before
            .edges
            .iter()
            .map(|(_, (s, t))| format!("[{},{}]", s.local_slot_value(), t.local_slot_value()))
            .collect();
        let pairs = |index: &RelationReachabilityIndex| -> String {
            let rows: Vec<String> = index
                .iter_pairs()
                .map(|(x, y, d)| format!("[{},{},{d}]", x.local_slot_value(), y.local_slot_value()))
                .collect();
            rows.join(",")
        };
        writeln!(
            file,
            "{{\"step\":{},\"op\":\"{}\",\"u\":{},\"v\":{},\"edges\":[{}],\"before\":[{}],\"after\":[{}]}}",
            self.1,
            operation.0,
            operation.1,
            operation.2,
            edges.join(","),
            pairs(before),
            pairs(after),
        )
        .expect("trace line writes");
        self.1 += 1;
    }
}

/// Commits of one to three relation moves (creates, removals, endpoint
/// moves) each leave the closure equal to a rebuild of the final edge set.
/// Every kernel step is traced as one model step.
#[test]
fn incremental_closure_equals_rebuild_after_every_relation_edit() {
    use super::closure::ClosureStep;
    let mut trace = Trace::open();
    let mut record = |step: ClosureStep,
                      before: &RelationReachabilityIndex,
                      after: &RelationReachabilityIndex| {
        let (name, u, v) = match step {
            ClosureStep::Insert(u, v) => ("insert", u, v),
            ClosureStep::Delete(u, v) => ("delete", u, v),
        };
        trace.record(
            before,
            after,
            (name, u.local_slot_value(), v.local_slot_value()),
        );
    };
    for seed in 1..=96_u64 {
        let mut random = Seeded(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
        let entities = 3 + random.below(5);
        let mut index = RelationReachabilityIndex::default();
        for step in 0..40 {
            let mut moves = std::collections::BTreeMap::new();
            for _ in 0..=random.below(3) {
                let slot = random.below(10);
                let coordinate = (random.below(4) != 0).then(|| {
                    (
                        entity(random.below(entities)),
                        entity(random.below(entities)),
                    )
                });
                moves.insert(relation(slot), coordinate);
            }
            let moves: Vec<_> = moves.into_iter().collect();
            index
                .apply_relations(&moves, UNBOUNDED, &mut free, Some(&mut record))
                .expect("an unbounded edit completes");
            assert_eq!(
                index,
                rebuilt(&index),
                "seed {seed} step {step}: incremental closure diverged from its rebuild"
            );
        }
    }
}

/// Whether a commit fits the declared depth depends on the graph it leaves,
/// not on the order of its edits: a move whose removal alone would leave a
/// long path, and a batch whose shortcut is applied last, both fit.
#[test]
fn capacity_is_judged_on_the_commit_final_closure() {
    let capacity = ReachabilityCapacity {
        maximum_depth: 2,
        maximum_pairs: u64::MAX,
    };
    let (a, b, c, d) = (entity(1), entity(2), entity(3), entity(4));
    let mut graph = RelationReachabilityIndex::default();
    let edges = [(1, (a, b)), (2, (b, c)), (3, (c, d)), (4, (a, c))];
    let created: Vec<_> = edges
        .iter()
        .map(|&(slot, coordinate)| (relation(slot), Some(coordinate)))
        .collect();
    graph
        .apply_relations(&created, capacity, &mut free, None)
        .expect("chain plus shortcut fits depth 2 whatever the relation order");
    assert_eq!(graph.distance(a, d), Some(2));
    let mut reversed = RelationReachabilityIndex::default();
    let backwards: Vec<_> = created.iter().rev().copied().collect();
    reversed
        .apply_relations(&backwards, capacity, &mut free, None)
        .expect("the same batch in the other order fits too");
    assert_eq!(reversed, graph);
    // Move the shortcut A -> C to B -> D: the final graph still fits.
    graph
        .apply_relation(relation(4), Some((b, d)), capacity, &mut free)
        .expect("a move whose final graph fits is accepted");
    assert_eq!(graph.distance(a, d), Some(2));
    assert_eq!(graph, rebuilt(&graph));
    // Removing the shortcut outright leaves A -> D at three hops: refused.
    let refused = graph.apply_relation(relation(4), None, capacity, &mut free);
    assert_eq!(
        refused,
        Err(ReachabilityClosureStop::DepthExceeded { maximum_depth: 2 })
    );
}

/// A diamond keeps both sides reachable when one side is cut, and a cycle
/// loses every pair the cut edge alone supported, its self pairs included.
#[test]
fn deletion_keeps_alternative_paths_and_drops_unsupported_cycles() {
    let (a, b, c, d) = (entity(1), entity(2), entity(3), entity(4));
    let mut index = RelationReachabilityIndex::default();
    for (slot, coordinate) in [(1, (a, b)), (2, (a, c)), (3, (b, d)), (4, (c, d))] {
        index
            .apply_relation(relation(slot), Some(coordinate), UNBOUNDED, &mut free)
            .expect("diamond edge");
    }
    assert_eq!(index.distance(a, d), Some(2));
    index
        .apply_relation(relation(1), None, UNBOUNDED, &mut free)
        .expect("cut one side");
    assert_eq!(
        index.distance(a, d),
        Some(2),
        "the other side still reaches d"
    );
    assert_eq!(index.distance(a, b), None);

    let mut cycle = RelationReachabilityIndex::default();
    for (slot, coordinate) in [(1, (a, b)), (2, (b, c)), (3, (c, a)), (4, (c, d))] {
        cycle
            .apply_relation(relation(slot), Some(coordinate), UNBOUNDED, &mut free)
            .expect("cycle edge");
    }
    assert_eq!(cycle.distance(a, a), Some(3));
    cycle
        .apply_relation(relation(3), None, UNBOUNDED, &mut free)
        .expect("cut the back edge");
    assert_eq!(
        cycle.distance(a, a),
        None,
        "a cycle does not support itself"
    );
    assert_eq!(cycle.distance(b, a), None);
    assert_eq!(cycle.distance(a, d), Some(3));
    assert_eq!(cycle, rebuilt(&cycle));
}

#[test]
fn a_path_longer_than_the_declared_depth_is_refused() {
    let capacity = ReachabilityCapacity {
        maximum_depth: 3,
        maximum_pairs: u64::MAX,
    };
    let mut chain = RelationReachabilityIndex::default();
    for slot in 1..=3 {
        chain
            .apply_relation(
                relation(slot),
                Some((entity(slot), entity(slot + 1))),
                capacity,
                &mut free,
            )
            .expect("a chain at the declared depth fits");
    }
    assert_eq!(chain.distance(entity(1), entity(4)), Some(3));
    let refused = chain.apply_relation(
        relation(4),
        Some((entity(4), entity(5))),
        capacity,
        &mut free,
    );
    assert_eq!(
        refused,
        Err(ReachabilityClosureStop::DepthExceeded { maximum_depth: 3 })
    );
}

#[test]
fn a_closure_larger_than_the_declared_pairs_is_refused() {
    let capacity = ReachabilityCapacity {
        maximum_depth: u32::MAX,
        maximum_pairs: 6,
    };
    let mut chain = RelationReachabilityIndex::default();
    for slot in 1..=3 {
        chain
            .apply_relation(
                relation(slot),
                Some((entity(slot), entity(slot + 1))),
                capacity,
                &mut free,
            )
            .expect("a four-node chain holds six pairs");
    }
    assert_eq!(chain.pair_count(), 6);
    let refused = chain.apply_relation(
        relation(4),
        Some((entity(4), entity(5))),
        capacity,
        &mut free,
    );
    assert_eq!(
        refused,
        Err(ReachabilityClosureStop::PairsExceeded { maximum_pairs: 6 })
    );
}
