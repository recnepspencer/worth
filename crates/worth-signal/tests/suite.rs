//! The reactive kernel through its public API.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::as_conversions,
    reason = "tests assert on fixed fixtures; a panic is the failure report"
)]
mod suite {
    mod async_graph;
    mod async_lifecycle;
    mod composition_vectors;
    mod declaration;
    mod delivery_byte_bound;
    mod delivery_window;
    mod dirty_cone;
    mod early_cutoff;
    mod edge_flights;
    mod edge_obligations;
    mod explain_causes;
    mod extension_upstream;
    mod flight_elections;
    mod joint;
    mod lean_scheduler_vectors;
    mod lean_vectors;
    mod marked_nodes;
    mod node_lifecycle;
    mod paced_requests;
    mod paged_edge_vectors;
    mod parallel_waves;
    pub(crate) mod plant;
    mod produced_key_relinking;
    mod produced_keys;
    mod push_on_change;
    mod quint_traces;
    mod range_scan;
    pub(crate) mod region_reads;
    mod row_sharing;
    mod same_revision_changes;
    mod settled_hydration;
    mod settled_rebind;
    pub(crate) mod settled_reopen;
    mod settled_subset_export;
    mod settled_subset_hydration;
    mod shared_entries;
    mod snapshot_mismatch;
    mod staged_acceptance;
    mod storage_faults;
    mod temporal_gates;
    mod tick_spans;
    mod tolerance;
    mod wave_faults;
}

use std::num::NonZeroUsize;

use worth_exec::{issue_root_work, unbounded_budget};
use worth_exec::{CancellationSource, ExecutionBudget, ExecutionRequestPolicy, Work};
use worth_id::{CommitSeq, RecoveryEpoch, Stamp};
use worth_ptree::{CountAndMaxStamp, Edit, HeapNodeStore, NodeStore, PTree, Stamped};
use worth_signal::{
    AsyncPolicy, AttemptId, Batch, Command, Completion, Error, Graph, NodeId, ObligationParts,
    Pending, Phase, Reads, RowChange, Serving, Signal, SourceId, Temporal, Tick,
};

pub fn stamp(seq: u64) -> Stamp {
    Stamp::new(RecoveryEpoch::FIRST, CommitSeq::new(seq))
}

/// A row as a store keeps it: its value and the commit that wrote it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Cell {
    pub value: i64,
    pub stamp: Stamp,
}

impl Stamped for Cell {
    fn stamp(&self) -> Stamp {
        self.stamp
    }
}

/// A graph whose sources hold heap [`Cell`] rows.
pub type CellGraph = Graph<u64, i64, Cell>;

/// A fresh node reading [`Cell`] rows: naming the row type lets the
/// computation read row fields.
pub fn over_cells<F>(compute: F) -> Signal<worth_signal::SignalFamily<u64, i64, Cell>>
where
    F: Fn(&mut Reads<'_, u64, i64, Cell>) -> Result<i64, Pending> + Send + Sync + 'static,
{
    Signal::derive(compute)
}

/// The store side of one source: the row tree the store owns, edited the
/// way a store edits it, handed to the graph as an O(1) snapshot with the
/// keys each commit changed.
pub struct Table<N: NodeStore<u64, Cell, CountAndMaxStamp> = HeapNodeStore> {
    pub source: SourceId,
    pub rows: PTree<u64, Cell, CountAndMaxStamp, N>,
    edits: Vec<(u64, Option<i64>)>,
}

impl Table {
    /// A new empty source of `graph`.
    pub fn new(graph: &mut CellGraph) -> Self {
        Self::over(graph, PTree::new(HeapNodeStore::new()))
    }
}

impl<N> Table<N>
where
    N: NodeStore<u64, Cell, CountAndMaxStamp, Handle: Send + Sync, Error: Send + std::fmt::Debug>
        + Clone
        + Send
        + Sync,
{
    /// A source of `graph` over `rows`.
    pub fn over(
        graph: &mut Graph<u64, i64, Cell, N>,
        rows: PTree<u64, Cell, CountAndMaxStamp, N>,
    ) -> Self {
        let source = graph.add_source(rows.clone()).expect("source");
        Self {
            source,
            rows,
            edits: Vec::new(),
        }
    }

    /// Writes `value` at `key` in the next staged commit.
    pub fn put(&mut self, key: u64, value: i64) -> &mut Self {
        self.edits.push((key, Some(value)));
        self
    }

    pub fn remove(&mut self, key: u64) -> &mut Self {
        self.edits.push((key, None));
        self
    }

    /// Applies the staged writes at commit `seq` and adds the snapshot and
    /// the keys it changed to `batch`.
    pub fn stage<V>(&mut self, batch: &mut Batch<u64, V, Cell, N>, seq: u64) {
        let at = stamp(seq);
        let mut tree = Vec::new();
        let mut changes = Vec::new();
        for (key, edit) in self.edits.drain(..) {
            match edit {
                Some(value) => {
                    tree.push(Edit::Put(key, Cell { value, stamp: at }));
                    changes.push(RowChange::Written { key });
                }
                None => {
                    tree.push(Edit::Remove(key));
                    changes.push(RowChange::Removed { key });
                }
            }
        }
        self.rows = self.rows.edit_batch(tree).expect("edit rows");
        batch.rows(self.source, self.rows.clone(), changes);
    }

    /// Commits the staged writes alone at `seq`.
    pub fn commit(
        &mut self,
        graph: &mut Graph<u64, i64, Cell, N>,
        seq: u64,
    ) -> Result<worth_signal::Invalidation, worth_signal::StoreFault<N::Error>> {
        let mut batch = Batch::new();
        self.stage(&mut batch, seq);
        graph.commit(stamp(seq), batch)
    }
}

/// Unbounded, uncancelled work under `policy`.
pub fn work(policy: ExecutionRequestPolicy) -> Work {
    issue_root_work(
        policy,
        unbounded_budget(),
        CancellationSource::new().token(),
    )
}

/// Uncancelled work under `policy` bounded to `units` work units.
pub fn budgeted(policy: ExecutionRequestPolicy, units: u64) -> Work {
    let units = std::num::NonZeroU64::new(units).expect("a positive ceiling");
    let budget = ExecutionBudget::bounded(units, std::num::NonZeroU64::MAX);
    issue_root_work(policy, budget, CancellationSource::new().token())
}

pub fn serial() -> Work {
    work(ExecutionRequestPolicy::Serial)
}

/// The policies every scheduling-independence test runs under.
pub fn policies() -> [ExecutionRequestPolicy; 4] {
    let automatic =
        |workers| ExecutionRequestPolicy::Automatic(NonZeroUsize::new(workers).expect("nonzero"));
    [
        ExecutionRequestPolicy::Serial,
        automatic(2),
        automatic(4),
        automatic(8),
    ]
}

/// Sets each input to its value in one commit numbered `seq`.
pub fn set_inputs<V, R>(graph: &mut Graph<u64, V, R>, seq: u64, writes: &[(NodeId, V)])
where
    V: Clone + PartialEq + Send + Sync,
    R: Stamped + Clone + PartialEq + Send + Sync,
{
    let mut batch = Batch::new();
    for (input, value) in writes {
        batch.set(*input, value.clone());
    }
    graph.commit(stamp(seq), batch).expect("commit");
}

/// A small deterministic generator, so sized tests need no seed plumbing.
pub struct Seed(pub u64);

impl Seed {
    pub fn below(&mut self, limit: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % limit
    }
}

/// What a reader shows for what it was served: the result, `1000 +` a
/// stale result, `-1` while loading and `-2` once failed.
pub fn shown(serving: Serving<'_, i64>) -> i64 {
    match serving {
        Serving::Ready(value) => *value,
        Serving::StaleWhileRevalidating(value) => 1000 + *value,
        Serving::Loading => -1,
        Serving::Failed => -2,
    }
}

/// One async node `fetch` whose request is the input `query`, and readers
/// that each read it while their own flag input is set.
pub struct Fetch {
    pub graph: Graph<u64, i64>,
    pub query: NodeId,
    pub fetch: NodeId,
    pub flags: Vec<NodeId>,
    pub readers: Vec<NodeId>,
    /// The commands the first settlement owed.
    pub first: Vec<Command<i64>>,
    tokens: std::collections::BTreeMap<u64, worth_signal::CompletionToken>,
    /// The tick the next commit moves the clock to.
    pub now: u64,
    seq: u64,
}

impl Fetch {
    /// Settled once with every flag set, so `fetch` started attempt 0.
    pub fn new(policy: AsyncPolicy, readers: usize) -> Self {
        let mut fetch = Self::declare(policy, readers);
        fetch.first = fetch.settle();
        fetch
    }

    /// Declared but never settled, as a graph is rebuilt after a restart.
    pub fn declare(policy: AsyncPolicy, readers: usize) -> Self {
        Self::with_pace(policy, readers, None)
    }

    fn with_pace(policy: AsyncPolicy, readers: usize, pace: Option<Temporal>) -> Self {
        let mut graph = Graph::new();
        let query = graph.add_input(1).expect("query");
        let mut spec = Signal::request(policy, move |reads| Ok(*reads.get(query)?));
        if let Some(pace) = pace {
            spec = spec.pace(pace);
        }
        let fetch = graph.add(spec).expect("fetch");
        let (mut flags, mut nodes) = (Vec::new(), Vec::new());
        for _ in 0..readers {
            let flag = graph.add_input(1).expect("flag");
            let reader = Signal::derive(move |reads| match *reads.get(flag)? {
                0 => Ok(0),
                _ => Ok(shown(reads.serving(fetch)?)),
            });
            flags.push(flag);
            nodes.push(graph.add(reader).expect("reader"));
        }
        Self {
            graph,
            query,
            fetch,
            flags,
            readers: nodes,
            first: Vec::new(),
            tokens: Default::default(),
            seq: 0,
            now: 0,
        }
    }

    /// Commits `batch` at the next stamp, then settles; the commands owed.
    pub fn commit(&mut self, mut batch: Batch<u64, i64>) -> Result<Vec<Command<i64>>, Error> {
        batch.advance_clock(Tick::new(self.now));
        self.seq += 1;
        self.graph.commit(stamp(self.seq), batch)?;
        Ok(self.settle())
    }

    pub fn settle(&mut self) -> Vec<Command<i64>> {
        let commands = self
            .graph
            .settle_eager(&serial())
            .expect("settle")
            .commands()
            .to_vec();
        for cmd in &commands {
            if let Command::Start { attempt, token, .. } = cmd {
                self.tokens.insert(attempt.get(), token.clone());
            }
        }
        commands
    }

    pub fn set(&mut self, input: NodeId, value: i64) -> Vec<Command<i64>> {
        let mut batch = Batch::new();
        batch.set(input, value);
        self.commit(batch).expect("commit")
    }

    /// Reports how `attempt` ended at the current tick.
    pub fn complete(
        &mut self,
        attempt: u64,
        completion: Completion<i64>,
    ) -> Result<Vec<Command<i64>>, Error> {
        let mut batch = Batch::new();
        batch.complete(self.fetch, self.tokens[&attempt].clone(), completion);
        self.commit(batch)
    }

    /// Moves the clock to `now`.
    pub fn at(&mut self, now: u64) -> Vec<Command<i64>> {
        self.now = now;
        self.commit(Batch::new()).expect("advance")
    }

    pub fn shown(&self, reader: usize) -> i64 {
        *self
            .graph
            .peek(self.readers[reader])
            .expect("reader")
            .expect("settled")
    }

    pub fn obligation(&self) -> ObligationParts<i64> {
        self.graph
            .export_obligations()
            .into_iter()
            .find(|part| part.node == self.fetch)
            .expect("fetch has an obligation")
    }

    pub fn phase(&self) -> Phase {
        self.obligation().phase
    }

    pub fn start(&self, attempt: u64, request: i64) -> Command<i64> {
        Command::Start {
            token: self.tokens[&attempt].clone(),
            node: self.fetch,
            attempt: AttemptId::new(attempt),
            request,
        }
    }

    pub fn cancel(&self, attempt: u64) -> Command<i64> {
        Command::Cancel {
            node: self.fetch,
            attempt: AttemptId::new(attempt),
        }
    }
}

fn issued(commands: &[Command<i64>], target: NodeId, number: u64) -> worth_signal::CompletionToken {
    commands
        .iter()
        .find_map(|cmd| match cmd {
            Command::Start {
                node,
                attempt,
                token,
                ..
            } if *node == target && attempt.get() == number => Some(token.clone()),
            Command::Start { .. } | Command::Cancel { .. } => None,
        })
        .expect("issued attempt")
}
