//! A fork of a graph whose nodes read many distinct keys, then one key
//! written on the fork and its cone settled. The fork and its first write
//! must stay flat as the readers grow tenfold: neither may copy the reverse
//! index of who reads which key, nor the index of who reads which node,
//! though the write moves a watcher onto a new upstream node.

use worth_ptree::{CountAndMaxStamp, Edit, HeapNodeStore, PTree};
use worth_signal::{AspectMask, Batch, FreshNode, RowChange, SourceId};

use crate::{
    alone, before_persistent_indexes as before, optimized, per_run, serial, stamp, PerRun, Row,
    RowGraph, RowReads,
};

type Rows = PTree<u64, Row, CountAndMaxStamp>;

/// A settled graph of `readers` eager readers, reader `k` reading row `k`,
/// each watched by a node that also reads a flag input once its reader
/// passes 1.
struct Readers {
    graph: RowGraph,
    source: SourceId,
    rows: Rows,
}

impl Readers {
    fn new(readers: u64) -> Self {
        let mut graph = RowGraph::new();
        let empty: Rows = PTree::new(HeapNodeStore::new());
        let source = graph.add_source(empty.clone()).expect("source");
        let flag = graph.add_input(10).expect("flag");
        for key in 0..readers {
            let reader = FreshNode::new(move |reads: &mut RowReads| {
                Ok(reads
                    .row(source, &key, AspectMask::ALL)?
                    .map_or(0, |row| row.value))
            });
            let reader = graph.add(reader).expect("reader");
            let watcher = FreshNode::new(move |reads: &mut RowReads| {
                let seen = *reads.get(reader)?;
                Ok(if seen > 1 {
                    seen + reads.get(flag)?
                } else {
                    seen
                })
            });
            graph.add(watcher).expect("watcher");
        }
        let at = stamp(1);
        let rows = empty
            .edit_batch((0..readers).map(|key| {
                Edit::Put(
                    key,
                    Row {
                        value: 1,
                        stamp: at,
                    },
                )
            }))
            .expect("rows");
        let mut batch = Batch::new();
        let changes = (0..readers).map(|key| RowChange::Written {
            key,
            aspects: AspectMask::ALL,
        });
        batch.rows(source, rows.clone(), changes);
        graph.commit(at, batch).expect("rows");
        graph.settle_eager(&serial()).expect("first settle");
        Self {
            graph,
            source,
            rows,
        }
    }

    /// The fork alone, and the fork with one key written and settled.
    fn cost(&self) -> (PerRun, PerRun) {
        // A debug graph checks its whole structure after every operation,
        // so there a few rounds only exercise the path.
        let rounds = if optimized() { 500 } else { 3 };
        let mut forks = Vec::with_capacity(rounds as usize);
        let fork = per_run(rounds, |_| forks.push(self.graph.clone()));
        drop(forks);
        let key = self.rows.len() as u64 / 2;
        let written = self
            .rows
            .insert(
                key,
                Row {
                    value: 2,
                    stamp: stamp(2),
                },
            )
            .expect("write");
        let work = serial();
        let write = per_run(rounds, |_| {
            let mut fork = self.graph.clone();
            let mut batch = Batch::new();
            let change = RowChange::Written {
                key,
                aspects: AspectMask::ALL,
            };
            batch.rows(self.source, written.clone(), [change]);
            fork.commit(stamp(2), batch).expect("commit");
            let report = fork.settle_eager(&work).expect("settle");
            assert_eq!(report.evaluated(), 2);
        });
        (fork, write)
    }
}

#[test]
fn fork_and_first_write_stay_flat_as_readers_grow_tenfold() {
    let _alone = alone();
    let (small_fork, small_write) = Readers::new(1_000).cost();
    let (large_fork, large_write) = Readers::new(10_000).cost();
    eprintln!("fork 1k readers:  {small_fork:?}");
    eprintln!("fork 10k readers: {large_fork:?}");
    eprintln!("fork+write+settle 1k readers:  {small_write:?}");
    eprintln!("fork+write+settle 10k readers: {large_write:?}");
    assert_eq!(small_fork.allocations, large_fork.allocations);
    // No per-node state is copied whole: not even one byte per node.
    assert!(large_fork.bytes * 4 <= small_fork.bytes * 5);
    // The structural self-checks of a debug graph walk every node.
    if optimized() {
        // O(log N): at most 1.25 times the allocations for ten times the readers.
        assert!(large_write.allocations * 4 <= small_write.allocations * 5);
        assert!(large_write.allocations * 100 <= before::READER_WRITE_ALLOCATIONS);
        assert!(large_write.bytes * 20 <= before::READER_WRITE_BYTES);
    }
}
