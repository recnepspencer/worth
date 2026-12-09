//! Performance gates on worth-signal, each counted from outside the core:
//! branch forks and hot settlement on a 1,000-node graph; forks with a
//! first write as the readers grow tenfold; many readers of one hot row and
//! node joining and leaving it; declaring and removing nodes on a fork; the
//! first memo write on a fork as the recipes grow tenfold; and naming the
//! dirty nodes, exporting one settled node and hydrating one node as the
//! bystanders grow tenfold.
mod suite {
    mod drag_forks;
    mod fan_in;
    mod hot_settle;
    mod hot_unlink;
    mod incremental_seam;
    mod memo_forks;
    mod node_churn;
    mod reader_forks;
}

use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use signal_perf_court::{allocations_during, Allocations};
use worth_exec::{CancellationSource, ExecutionBudget, ExecutionRequestPolicy, Work};
use worth_id::{CommitSeq, RecoveryEpoch, Stamp};
use worth_ptree::{CountAndMaxStamp, Edit, HeapNodeStore, PTree, Stamped};
use worth_signal::{AspectMask, Batch, FreshNode, Graph, NodeId, Reads, RowChange};
use worth_value::{Clock, SystemClock};

/// A stored row: its value and the commit that wrote it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Row {
    pub value: i64,
    pub stamp: Stamp,
}

impl Stamped for Row {
    fn stamp(&self) -> Stamp {
        self.stamp
    }
}

type Rows = PTree<u64, Row, CountAndMaxStamp>;
pub type RowGraph = Graph<u64, i64, Row>;
pub type RowReads<'g> = Reads<'g, u64, i64, Row>;

pub const NODES: usize = 1_000;
pub const INPUTS: usize = 20;

pub fn stamp(seq: u64) -> Stamp {
    Stamp::new(RecoveryEpoch::FIRST, CommitSeq::new(seq))
}

pub fn serial() -> Work {
    Work::new(
        ExecutionRequestPolicy::Serial,
        ExecutionBudget::new(None, None),
        CancellationSource::new().token(),
    )
}

/// A settled 1,000-node graph over `rows` rows: 400 cells each reading an
/// input and one row by key, 400 bands each scanning `rows / 400` rows, and
/// 200 sums each reading two cells and two bands.
pub struct Drag {
    pub graph: RowGraph,
    pub inputs: Vec<NodeId>,
    pub seq: u64,
}

impl Drag {
    pub fn new(rows: u64) -> Self {
        let mut graph = RowGraph::new();
        let empty: Rows = PTree::new(HeapNodeStore::new());
        let source = graph.add_source(empty.clone()).expect("source");
        let inputs: Vec<NodeId> = (0..INPUTS)
            .map(|at| graph.add_input(at as i64).expect("input"))
            .collect();
        let band = rows / 400;
        let mut cells = Vec::new();
        for at in 0..400u64 {
            let input = inputs[at as usize % INPUTS];
            let key = at * band;
            let cell = FreshNode::new(move |reads: &mut RowReads| {
                let row = reads
                    .row(source, &key, AspectMask::ALL)?
                    .map_or(0, |row| row.value);
                Ok(reads.get(input)? + row)
            });
            cells.push(graph.add(cell).expect("cell"));
        }
        let mut bands = Vec::new();
        for at in 0..400u64 {
            let (low, high) = (at * band, at * band + band - 1);
            let node = FreshNode::new(move |reads: &mut RowReads| {
                let mut sum = 0;
                reads.scan(source, &low..=&high, |_, row| sum += row.value)?;
                Ok(sum)
            });
            bands.push(graph.add(node).expect("band"));
        }
        for at in 0..200usize {
            let parts = [cells[at], cells[at + 200], bands[at], bands[at + 200]];
            let sum = FreshNode::new(move |reads| {
                let mut total = 0;
                for part in parts {
                    total += reads.get(part)?;
                }
                Ok(total)
            });
            graph.add(sum).expect("sum");
        }
        assert_eq!(graph.len(), NODES + INPUTS);
        let at = stamp(1);
        let row = |key: u64| Row {
            value: (key % 13) as i64,
            stamp: at,
        };
        let tree = empty
            .edit_batch((0..rows).map(|key| Edit::Put(key, row(key))))
            .expect("rows");
        let changes = (0..rows).map(|key| RowChange::Written {
            key,
            aspects: AspectMask::ALL,
        });
        let mut batch = Batch::new();
        batch.rows(source, tree, changes);
        graph.commit(at, batch).expect("rows");
        graph.settle_eager(&serial()).expect("first settle");
        Self {
            graph,
            inputs,
            seq: 1,
        }
    }

    /// One drag step: move input `at` to `value`, then settle.
    pub fn step(graph: &mut RowGraph, seq: u64, input: NodeId, value: i64) -> u64 {
        let mut batch = Batch::new();
        batch.set(input, value);
        graph.commit(stamp(seq), batch).expect("commit");
        graph.settle_eager(&serial()).expect("settle").evaluated()
    }
}

/// The same courts run against the graph before Seam B (`13e8d11a5f`), in
/// release: every fork deep-copied each node's slot, reads and the source's
/// private row tree. Counts are exact; times are from the reference machine
/// and gate with headroom for machine noise.
pub mod before {
    use std::time::Duration;

    pub const FORK_ALLOCATIONS: u64 = 2_291;
    pub const FORK_BYTES: u64 = 569_576;
    pub const FORK_STEP_ALLOCATIONS: u64 = 2_426;
    pub const HOT_SETTLE_ALLOCATIONS: u64 = 125;
    pub const HOT_SETTLE_BYTES: u64 = 25_776;
    pub const HOT_SETTLE_TIME: Duration = Duration::from_nanos(7_030);
}

/// The reader-fork court run against `62b29a133d`, in release, at 10,000
/// readers: the first row write after a fork copied the source's whole
/// reverse index, and the first watcher relink copied every node's
/// dependent list.
pub mod before_persistent_indexes {
    pub const READER_WRITE_ALLOCATIONS: u64 = 21_705;
    pub const READER_WRITE_BYTES: u64 = 2_943_882;
}

/// Whether the comparisons with [`before`] apply: only in release, since a
/// debug graph runs structural self-checks that allocate and take time.
pub fn optimized() -> bool {
    !cfg!(debug_assertions)
}

/// Whether the absolute time gates apply: in release, and off CI. The
/// times in [`before`] were measured on a developer machine, so a shared
/// runner's speed says nothing against them; allocation and byte gates,
/// and time ratios measured within one run, hold anywhere.
pub fn timed() -> bool {
    optimized() && std::env::var_os("CI").is_none()
}

/// Runs one court at a time, so no court's timing shares the machine with
/// another's graph building.
pub fn alone() -> MutexGuard<'static, ()> {
    static COURT: Mutex<()> = Mutex::new(());
    COURT.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What `rounds` runs of `each` cost per run: allocations, bytes and time.
#[derive(Clone, Copy, Debug)]
pub struct PerRun {
    pub allocations: u64,
    pub bytes: u64,
    pub time: Duration,
}

pub fn per_run(rounds: u32, mut each: impl FnMut(u32)) -> PerRun {
    let clock = SystemClock::new();
    let started = clock.monotonic();
    let ((), tally): ((), Allocations) = allocations_during(|| (0..rounds).for_each(&mut each));
    let elapsed = clock.monotonic().saturating_duration_since(started);
    PerRun {
        allocations: tally.count() / u64::from(rounds),
        bytes: tally.bytes() / u64::from(rounds),
        time: elapsed / rounds,
    }
}
