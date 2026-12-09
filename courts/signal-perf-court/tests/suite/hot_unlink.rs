//! Every reader of one hot node leaving it at once: each unlink finds the
//! reader's place in the hot node's dependents by index, so the readers
//! leave in near-linear total time rather than one scan of the list each.

use worth_signal::{Batch, FreshNode, NodeId};

use crate::{alone, optimized, per_run, serial, stamp, PerRun, RowGraph, RowReads};

/// `readers` eager nodes reading input `hot` while input `flag` is 0.
struct Crowd {
    graph: RowGraph,
    flag: NodeId,
    readers: u64,
}

impl Crowd {
    fn new(readers: u64) -> Self {
        let mut graph = RowGraph::new();
        let hot = graph.add_input(1).expect("hot");
        let flag = graph.add_input(0).expect("flag");
        for _ in 0..readers {
            let reader = FreshNode::new(move |reads: &mut RowReads| match *reads.get(flag)? {
                0 => Ok(*reads.get(hot)?),
                _ => Ok(0),
            });
            graph.add(reader).expect("reader");
        }
        graph.settle_eager(&serial()).expect("settle");
        Self {
            graph,
            flag,
            readers,
        }
    }

    /// A fork setting `flag` and settling: every reader leaves `hot`.
    fn leave(&self) -> PerRun {
        let mut fork = self.graph.clone();
        per_run(1, |_| {
            let mut batch = Batch::new();
            batch.set(self.flag, 1);
            fork.commit(stamp(1), batch).expect("commit");
            let report = fork.settle_eager(&serial()).expect("settle");
            assert_eq!(report.evaluated(), self.readers);
        })
    }
}

#[test]
fn every_reader_leaves_a_hot_node_in_near_linear_time() {
    let _alone = alone();
    // A debug graph checks its whole structure after every declaration,
    // so there small crowds only exercise the path.
    let (few, many) = if optimized() {
        (1_000, 20_000)
    } else {
        (10, 200)
    };
    let small = Crowd::new(few).leave();
    let large = Crowd::new(many).leave();
    eprintln!("{few} readers leave a hot node:  {small:?}");
    eprintln!("{many} readers leave a hot node: {large:?}");
    if optimized() {
        // Twenty times the readers: about 26 times the time by index, about
        // 100 times with a scan per unlink. Both are measured in one run.
        assert!(large.allocations <= small.allocations * 30);
        assert!(large.time <= small.time * 40);
    }
}
