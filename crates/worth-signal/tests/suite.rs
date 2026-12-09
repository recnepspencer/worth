//! The reactive kernel through its public API.
mod suite {
    mod async_graph;
    mod async_hydration;
    mod async_lifecycle;
    mod delivery_window;
    mod dirty_cone;
    mod early_cutoff;
    mod explain_causes;
    mod lean_vectors;
    mod memo_tiers;
    mod parallel_waves;
    mod quint_traces;
    mod range_scan;
    mod temporal_gates;
    mod tolerance;
}

use std::num::NonZeroUsize;

use worth_exec::{CancellationSource, ExecutionBudget, ExecutionRequestPolicy, Work};
use worth_id::{CommitSeq, RecoveryEpoch, Stamp};
use worth_signal::{
    AsyncNode, AsyncPolicy, AttemptId, Batch, Command, Completion, Error, FreshNode, Graph, NodeId,
    ObligationParts, Phase, Serving, Tick,
};

pub fn stamp(seq: u64) -> Stamp {
    Stamp::new(RecoveryEpoch::FIRST, CommitSeq::new(seq))
}

/// Unbounded, uncancelled work under `policy`.
pub fn work(policy: ExecutionRequestPolicy) -> Work {
    Work::new(
        policy,
        ExecutionBudget::new(None, None),
        CancellationSource::new().token(),
    )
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
pub fn set_inputs<K, V>(graph: &mut Graph<K, V>, seq: u64, writes: &[(NodeId, V)])
where
    K: Ord + Clone + Send + Sync,
    V: Clone + PartialEq + Send + Sync,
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
        let mut graph = Graph::new();
        let query = graph.add_input(1).expect("query");
        let fetch = graph
            .add(AsyncNode::new(policy, move |reads| Ok(*reads.get(query)?)))
            .expect("fetch");
        let (mut flags, mut nodes) = (Vec::new(), Vec::new());
        for _ in 0..readers {
            let flag = graph.add_input(1).expect("flag");
            let reader = FreshNode::new(move |reads| match *reads.get(flag)? {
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

    /// Hydrates `parts` at the next stamp, then settles.
    pub fn hydrate(
        &mut self,
        parts: Vec<ObligationParts<i64>>,
    ) -> Result<Vec<Command<i64>>, Error> {
        self.seq += 1;
        self.graph.hydrate_obligations(stamp(self.seq), parts)?;
        Ok(self.settle())
    }

    pub fn settle(&mut self) -> Vec<Command<i64>> {
        self.graph
            .settle_eager(&serial())
            .expect("settle")
            .commands()
            .to_vec()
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
        batch.complete(self.fetch, AttemptId::new(attempt), completion);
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
