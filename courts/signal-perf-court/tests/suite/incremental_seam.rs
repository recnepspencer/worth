//! The incremental seam a store layered on worth-signal checkpoints and
//! reopens through: naming the dirty nodes, exporting the settled state of
//! the nodes one commit settled, and hydrating one node on demand after a
//! cold reopen. Each must cost what the one node touched costs, flat as
//! the bystanders grow tenfold, where the whole-graph export it replaces
//! grows with them.

use worth_ptree::{CountAndMaxStamp, Edit, HeapNodeStore, PTree};
use worth_signal::{AspectMask, Batch, FreshNode, NodeId, RowChange, Settlement};

use crate::{alone, optimized, per_run, serial, stamp, PerRun, Row, RowGraph, RowReads};

type Rows = PTree<u64, Row, CountAndMaxStamp>;

const ROUNDS: u32 = 2_000;

/// `target`, settled as asked, reading input `hot` and row 7, then
/// `bystanders` eager nodes
/// reading input `still`, over 64 rows committed at 1. `hot` and `target`
/// sit on the first, full page of node state whatever the bystanders, so
/// the scales compare the same page copies.
struct Wide {
    graph: RowGraph,
    hot: NodeId,
    target: NodeId,
}

impl Wide {
    /// Declared and committed, nothing settled: a graph reopened cold.
    fn cold(bystanders: u64, settlement: Settlement) -> Self {
        let mut graph = RowGraph::new();
        let empty: Rows = PTree::new(HeapNodeStore::new());
        let source = graph.add_source(empty.clone()).expect("source");
        let hot = graph.add_input(0).expect("hot");
        let target = FreshNode::new(move |reads: &mut RowReads| {
            let row = reads.row(source, &7, AspectMask::ALL)?;
            Ok(reads.get(hot)? + row.map_or(0, |row| row.value))
        });
        let target = match settlement {
            Settlement::Eager => graph.add(target),
            Settlement::Lazy => graph.add(target.lazy()),
        };
        let target = target.expect("target");
        let still = graph.add_input(1).expect("still");
        for at in 0..bystanders as i64 {
            let bystander = FreshNode::new(move |reads: &mut RowReads| Ok(reads.get(still)? + at));
            graph.add(bystander).expect("bystander");
        }
        let at = stamp(1);
        let row = |key: u64| Row {
            value: key as i64,
            stamp: at,
        };
        let rows = empty
            .edit_batch((0..64).map(|key| Edit::Put(key, row(key))))
            .expect("rows");
        let changes = (0..64).map(|key| RowChange::Written {
            key,
            aspects: AspectMask::ALL,
        });
        let mut batch = Batch::new();
        batch.rows(source, rows, changes);
        graph.commit(at, batch).expect("rows");
        Self { graph, hot, target }
    }

    /// Settled, then `hot` written at 2: `target` alone is dirty, logged
    /// as a lazy mark if it is lazy.
    fn one_dirty(bystanders: u64, settlement: Settlement) -> Self {
        let mut wide = Self::cold(bystanders, settlement);
        wide.graph.settle_eager(&serial()).expect("settle");
        let mut batch = Batch::new();
        batch.set(wide.hot, 5);
        wide.graph.commit(stamp(2), batch).expect("commit");
        wide
    }

    /// Naming the one dirty node.
    fn marked(&self) -> PerRun {
        per_run(ROUNDS, |_| {
            assert!(self.graph.has_marked());
            assert_eq!(self.graph.marked(), [self.target]);
        })
    }

    /// Exporting the node the last settlement settled, against exporting
    /// the whole graph.
    fn export(mut self) -> (PerRun, PerRun) {
        self.graph.settle_eager(&serial()).expect("settle");
        let named = per_run(ROUNDS, |_| {
            let parts = self.graph.export_settled_nodes([self.target]);
            assert_eq!(parts.nodes.len(), 1);
        });
        let whole = per_run(20, |_| {
            self.graph.export_settled();
        });
        (named, whole)
    }

    /// Hydrating `hot` and `target` on forks of a cold graph, from the
    /// parts the settled graph exports for them.
    fn hydrate_one(bystanders: u64) -> PerRun {
        let live = Self::one_dirty(bystanders, Settlement::Eager);
        let mut live = live.graph;
        live.settle_eager(&serial()).expect("settle");
        let cold = Self::cold(bystanders, Settlement::Eager);
        let cold_graph = cold.graph;
        let parts = live.export_settled_nodes([cold.hot, cold.target]);
        assert_eq!(parts.nodes.len(), 2);
        let rounds = if optimized() { ROUNDS } else { 3 };
        let mut prepared: Vec<_> = (0..rounds)
            .map(|_| (cold_graph.clone(), parts.clone()))
            .collect();
        let mut hydrated = Vec::with_capacity(rounds as usize);
        let run = per_run(rounds, |_| {
            let (mut fork, parts) = prepared.pop().expect("prepared");
            fork.hydrate_settled_subset(parts).expect("hydrate");
            hydrated.push(fork);
        });
        let fork = hydrated.pop().expect("hydrated");
        assert!(fork.is_current(cold.target).expect("target"));
        assert_eq!(fork.marked().len() as u64, bystanders);
        run
    }
}

/// The bystander counts compared: 1,000 and 10,000 in release. A debug
/// graph checks its whole structure after every declaration, so there
/// small graphs only exercise the path.
fn scales() -> (u64, u64) {
    match optimized() {
        true => (1_000, 10_000),
        false => (10, 100),
    }
}

/// `large` costs at most 1.25 times `small` in allocations and bytes.
fn flat(small: PerRun, large: PerRun) -> bool {
    large.allocations * 4 <= small.allocations * 5 && large.bytes * 4 <= small.bytes * 5
}

#[test]
fn naming_the_dirty_nodes_stays_flat_as_the_graph_grows_tenfold() {
    let _alone = alone();
    let (few, many) = scales();
    for settlement in [Settlement::Eager, Settlement::Lazy] {
        let small = Wide::one_dirty(few, settlement).marked();
        let large = Wide::one_dirty(many, settlement).marked();
        eprintln!("has_marked+marked, 1 {settlement:?} dirty of 1k:  {small:?}");
        eprintln!("has_marked+marked, 1 {settlement:?} dirty of 10k: {large:?}");
        assert!(flat(small, large));
        if optimized() {
            assert!(large.time * 4 <= small.time * 5 + std::time::Duration::from_nanos(200));
        }
    }
}

#[test]
fn exporting_the_settled_node_stays_flat_where_the_whole_export_grows() {
    let _alone = alone();
    let (few, many) = scales();
    let (small, small_whole) = Wide::one_dirty(few, Settlement::Eager).export();
    let (large, large_whole) = Wide::one_dirty(many, Settlement::Eager).export();
    eprintln!("export_settled_nodes, 1 of 1k:  {small:?}");
    eprintln!("export_settled_nodes, 1 of 10k: {large:?}");
    eprintln!("export_settled, 1k:  {small_whole:?}");
    eprintln!("export_settled, 10k: {large_whole:?}");
    assert!(flat(small, large));
    assert!(large_whole.bytes >= small_whole.bytes * 8);
    if optimized() {
        assert!(large.time * 4 <= small.time * 5 + std::time::Duration::from_nanos(200));
        assert!(large.time * 100 <= large_whole.time);
    }
}

#[test]
fn hydrating_one_node_after_a_cold_reopen_stays_flat_as_the_graph_grows_tenfold() {
    let _alone = alone();
    let (few, many) = scales();
    let small = Wide::hydrate_one(few);
    let large = Wide::hydrate_one(many);
    eprintln!("hydrate_settled_subset, 1 of 1k:  {small:?}");
    eprintln!("hydrate_settled_subset, 1 of 10k: {large:?}");
    if optimized() {
        assert!(flat(small, large));
        // Hydrating 1 of 10k walks a deeper persistent tree (~log2(10k)/log2(1k) = 1.33x)
        // than 1 of 1k while keeping allocations flat (lat(small, large) above).
        // Allow 2x wall-time headroom so x86_64 CI L2 jitter never flakes while catching 10x O(N).
        assert!(large.time <= small.time * 2 + std::time::Duration::from_micros(2));
    }
}
