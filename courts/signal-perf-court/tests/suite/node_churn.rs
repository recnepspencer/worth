//! Declaring one node and removing another on a fork of a settled graph.
//! Neither may copy the graph's per-node state whole: the kinds, slots,
//! dependents and flags are shared in pages, so the cost stays flat as the
//! graph grows tenfold.

use worth_signal::{Batch, FreshNode, NodeId};

use crate::{alone, optimized, per_run, serial, stamp, PerRun, RowGraph, RowReads};

/// `nodes` inputs, each read by one eager reader.
struct Pairs {
    graph: RowGraph,
    leaf: NodeId,
}

impl Pairs {
    fn new(nodes: usize) -> Self {
        let mut graph = RowGraph::new();
        let mut leaf = None;
        for at in 0..nodes {
            let input = graph.add_input(at as i64).expect("input");
            let reader = FreshNode::new(move |reads: &mut RowReads| Ok(reads.get(input)? + 1));
            let reader = graph.add(reader).expect("reader");
            if at == nodes / 2 {
                leaf = Some(reader);
            }
        }
        graph.settle_eager(&serial()).expect("settle");
        Self {
            graph,
            leaf: leaf.expect("leaf"),
        }
    }

    /// A fork declaring an input, removing a reader and settling.
    fn churn(&self) -> PerRun {
        let rounds = if optimized() { 500 } else { 3 };
        let work = serial();
        per_run(rounds, |_| {
            let mut fork = self.graph.clone();
            fork.add_input(-1).expect("declare");
            let mut batch = Batch::new();
            batch.remove(self.leaf);
            fork.commit(stamp(1), batch).expect("remove");
            fork.settle_eager(&work).expect("settle");
        })
    }
}

#[test]
fn declaring_and_removing_a_node_on_a_fork_stays_flat_as_the_graph_grows() {
    let _alone = alone();
    let small = Pairs::new(1_000).churn();
    let large = Pairs::new(10_000).churn();
    eprintln!("fork+declare+remove 2k nodes:  {small:?}");
    eprintln!("fork+declare+remove 20k nodes: {large:?}");
    if optimized() {
        assert!(large.allocations * 4 <= small.allocations * 5);
        assert!(large.bytes * 4 <= small.bytes * 5);
    }
}
