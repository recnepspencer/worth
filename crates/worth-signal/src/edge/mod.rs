//! Edge facades: transient coordination for callers that hold no durable
//! state. An edge times out a request, coalesces fetches or paces a wake;
//! every durable decision stays with the store behind it.
//!
//! [`EdgeGraph`] owns the ceremony a graph without MVCC snapshots needs:
//! its own commit sequence, a serial settlement and a clock that only
//! moves forward. [`ObligationPool`] and [`FlightTable`] build on it.
//! [`OnceFlightTable`] needs neither: `election` decides who leads and who
//! may wait.

mod election;
mod flight;
mod pool;

pub use election::{Landing, Lineage};
pub use flight::{
    FlightLook, FlightPolicy, FlightTable, FlightTicket, Joined, OnceFlightTable, OnceFlightTicket,
};
pub use pool::{Obligation, ObligationPool, ObligationTicket};

use worth_exec::{
    issue_root_work, unbounded_budget, CancellationSource, ExecutionRequestPolicy, Work,
};
use worth_id::Stamp;
use worth_ptree::HeapNodeStore;

use crate::graph::{
    Batch, External, Graph, GraphValue, NoRegions, NodeId, NodeSpec, ObligationParts, Serving,
    SettleReport, Signal,
};
use crate::{Error, Tick};

/// An async request on an edge graph.
pub type EdgeRequest<V> = Signal<u64, V, Stamp, HeapNodeStore, NoRegions, External>;

/// A graph for one edge's state machine. Each batch commits at the next
/// sequence number of a single recovery epoch and settles serially, so
/// the caller sees only inputs, nodes, the clock and what to start.
pub struct EdgeGraph<V: GraphValue> {
    graph: Graph<u64, V>,
}

impl<V: GraphValue> Default for EdgeGraph<V> {
    fn default() -> Self {
        Self::new()
    }
}

impl<V: GraphValue> EdgeGraph<V> {
    /// An empty graph at clock [`Tick::ZERO`].
    pub fn new() -> Self {
        Self {
            graph: Graph::new(),
        }
    }

    pub fn add_input(&mut self, value: V) -> Result<NodeId, Error> {
        self.graph.add_input(value)
    }

    /// Adds a derived node. It has no output until it first settles.
    pub fn add(&mut self, spec: impl Into<NodeSpec<u64, V>>) -> Result<NodeId, Error> {
        self.graph.add(spec)
    }

    /// Adds an async request that is always demanded: it starts whenever
    /// its gates open, with no reader of its own to keep it running.
    pub fn add_demanded(&mut self, request: EdgeRequest<V>) -> Result<NodeId, Error> {
        let node = self.graph.add(request)?;
        self.graph
            .add(Signal::derive(move |reads| reads.get(node).cloned()))?;
        Ok(node)
    }

    /// Commits `batch` at the next sequence number without settling, so a
    /// pull through [`EdgeGraph::get`] sees it before anything starts.
    pub fn commit(&mut self, batch: Batch<u64, V>) -> Result<(), Error> {
        let stamp = self
            .graph
            .revision()
            .next_commit()
            // The sequence is the graph's logical clock: it never wraps.
            .map_err(|_| Error::TimeOverflow)?;
        self.graph.commit(stamp, batch)?;
        Ok(())
    }

    /// Settles every dirty node: what changed, what to start and cancel.
    pub fn settle(&mut self) -> Result<SettleReport<V>, Error> {
        Ok(self.graph.settle_eager(&serial())?)
    }

    /// [`EdgeGraph::commit`], then [`EdgeGraph::settle`], with nothing
    /// observable between them.
    pub fn commit_and_settle(&mut self, batch: Batch<u64, V>) -> Result<SettleReport<V>, Error> {
        self.commit(batch)?;
        self.settle()
    }

    /// Moves the clock to `now` and settles. An earlier `now` keeps the
    /// clock where it is, so a caller's reading may lag another's.
    pub fn advance(&mut self, now: Tick) -> Result<SettleReport<V>, Error> {
        let mut batch = Batch::new();
        batch.advance_clock(now.max(self.graph.clock()));
        self.commit_and_settle(batch)
    }

    /// How many batches this graph has committed: distinct for each, so it
    /// can tell one write of an input from the next.
    pub fn commits(&self) -> u64 {
        self.graph.revision().seq().get()
    }

    pub fn clock(&self) -> Tick {
        self.graph.clock()
    }

    /// The earliest tick at which a gate, timeout or retry is due.
    pub fn next_wake(&self) -> Option<Tick> {
        self.graph.next_wake()
    }

    /// The output of `node` as it stands, without settling it.
    pub fn peek(&self, node: NodeId) -> Result<Option<&V>, Error> {
        self.graph.peek(node)
    }

    /// What `node` serves now: an async node's loading, failed, ready or
    /// stale result.
    pub fn serving(&self, node: NodeId) -> Result<Serving<'_, V>, Error> {
        self.graph.serving(node)
    }

    /// The output of `node`, settling it and what it reads first. Only the
    /// next [`EdgeGraph::settle`] starts work it demands.
    pub fn get(&mut self, node: NodeId) -> Result<Option<&V>, Error> {
        Ok(self.graph.get(node, &serial())?)
    }

    /// Whether an attempt of the async `node` is running.
    pub(crate) fn is_running(&self, node: NodeId) -> bool {
        self.graph.is_running(node)
    }

    /// Each async node's obligation as it stands.
    pub fn obligations(&self) -> Vec<ObligationParts<V>> {
        self.graph.export_obligations()
    }
}

/// Unbounded serial work, fresh for each settlement: an edge graph is
/// shared across threads, and a `Work` ledger is not.
fn serial() -> Work {
    let budget = unbounded_budget();
    let token = CancellationSource::new().token();
    issue_root_work(ExecutionRequestPolicy::Serial, budget, token)
}
