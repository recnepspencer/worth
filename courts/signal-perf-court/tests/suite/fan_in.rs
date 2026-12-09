//! Many nodes reading one hot row and one hot node. Declaring and settling
//! them must stay near linear, never copying the hot row's reader list per
//! reader added, and a fork whose first write moves one more node onto the
//! hot row and node must stay flat as the readers grow tenfold.

use worth_ptree::{CountAndMaxStamp, Edit, HeapNodeStore, PTree};
use worth_signal::{AspectMask, Batch, FreshNode, NodeId, RowChange};

use crate::{alone, optimized, per_run, serial, stamp, PerRun, Row, RowGraph, RowReads};

type Rows = PTree<u64, Row, CountAndMaxStamp>;

/// `readers` eager nodes each reading row 0 and input `hot`, and `switch`,
/// which reads both too once input `flag` is set.
struct HotSpot {
    graph: RowGraph,
    flag: NodeId,
}

impl HotSpot {
    /// The settled graph, and what declaring and settling the readers cost.
    fn new(readers: u64) -> (Self, PerRun) {
        let mut graph = RowGraph::new();
        let empty: Rows = PTree::new(HeapNodeStore::new());
        let source = graph.add_source(empty.clone()).expect("source");
        let hot = graph.add_input(1).expect("hot");
        let flag = graph.add_input(0).expect("flag");
        let row = Row {
            value: 1,
            stamp: stamp(1),
        };
        let rows = empty.edit_batch([Edit::Put(0, row)]).expect("rows");
        let mut batch = Batch::new();
        let change = RowChange::Written {
            key: 0,
            aspects: AspectMask::ALL,
        };
        batch.rows(source, rows, [change]);
        graph.commit(stamp(1), batch).expect("rows");
        let hot_reads = move |reads: &mut RowReads| {
            let row = reads
                .row(source, &0, AspectMask::ALL)?
                .map_or(0, |row| row.value);
            Ok(row + reads.get(hot)?)
        };
        let build = per_run(1, |_| {
            for _ in 0..readers {
                graph.add(FreshNode::new(hot_reads)).expect("reader");
            }
            let switch = FreshNode::new(move |reads: &mut RowReads| match *reads.get(flag)? {
                0 => Ok(0),
                _ => hot_reads(reads),
            });
            graph.add(switch).expect("switch");
            graph.settle_eager(&serial()).expect("settle");
        });
        (Self { graph, flag }, build)
    }

    /// A fork with `flag` set and settled: `switch` joins the readers of
    /// the hot row and node.
    fn join(&self) -> PerRun {
        let rounds = if optimized() { 500 } else { 3 };
        let work = serial();
        per_run(rounds, |_| {
            let mut fork = self.graph.clone();
            let mut batch = Batch::new();
            batch.set(self.flag, 1);
            fork.commit(stamp(2), batch).expect("commit");
            let report = fork.settle_eager(&work).expect("settle");
            assert_eq!(report.evaluated(), 1);
        })
    }
}

#[test]
fn hot_fan_in_builds_near_linearly_and_a_fork_joins_it_flat() {
    let _alone = alone();
    let (small, small_build) = HotSpot::new(1_000);
    let (large, large_build) = HotSpot::new(10_000);
    let (small_join, large_join) = (small.join(), large.join());
    eprintln!("build 1k hot readers:  {small_build:?}");
    eprintln!("build 10k hot readers: {large_build:?}");
    eprintln!("fork+join 1k hot readers:  {small_join:?}");
    eprintln!("fork+join 10k hot readers: {large_join:?}");
    if optimized() {
        // Copying the reader list per reader added would take 100 times
        // the bytes for ten times the readers.
        assert!(large_build.bytes <= small_build.bytes * 15);
        assert!(large_build.allocations <= small_build.allocations * 15);
        assert!(large_join.allocations * 4 <= small_join.allocations * 5);
        assert!(large_join.bytes * 4 <= small_join.bytes * 5);
    }
}
