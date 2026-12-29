//! The derived-value graph: inputs, keyed row sources, derived nodes, and
//! the machinery that keeps them current.
//!
//! A commit applies one atomic [`Batch`] under a new stamp: input writes,
//! the caller's new row snapshot for each source it names with the keys it
//! changed, the clock and async results. It marks the dirty cone through
//! the reverse indexes and the verified cone walk; nothing evaluates then.
//! [`Graph::settle_eager`] brings eager nodes up to date in topological
//! waves, each run through [`Work::map_ordered`]; [`Graph::get`] brings one
//! node up to date on demand. Either way a node evaluates only after every
//! node it reads has settled, so no evaluation ever sees a mix of old and
//! new inputs.
//!
//! Async nodes live in the same graph. Settling one recomputes its request
//! and keeps its obligation in step with who reads it; the host is told what
//! to start and cancel through [`SettleReport::commands`] and reports how
//! attempts end through [`Batch::complete`].
//!
//! The declared nodes are an immutable schema every fork shares; a branch
//! holds only per-node state, in pages a fork shares until it writes them,
//! and its reverse indexes, obligations and wakes in persistent trees, so
//! [`Graph::clone`] costs the same whatever the row count, and the first
//! write after a fork copies a page or a tree path, never a whole index. A
//! source's rows are the caller's own tree, never a copy. A row the store
//! fails to load refuses the call with [`StoreFault::Storage`](crate::StoreFault::Storage) and leaves the
//! graph as it was.
//!
//! Nodes come and go: [`Batch::remove`] takes one out in a commit,
//! invalidating whatever read it, and a later node may reuse its slot under
//! a new [`NodeId`]. [`Graph::export_settled`] and
//! [`Graph::hydrate_settled`] carry settled nodes across a cold reopen;
//! [`Graph::export_settled_nodes`] and [`Graph::hydrate_settled_subset`]
//! carry just the nodes named, at a cost bounded by them, not the graph,
//! and [`Graph::marked`] names the nodes not up to date without visiting
//! the clean ones.

mod accessors;
mod apply;
mod asynchronous;
mod batch;
mod bounds;
mod branch;
mod commit;
mod demand;
mod dependency;
mod dependents;
mod edges;
mod evaluate;
mod explain;
mod flags;
mod frontier;
mod hot;
mod hydrate;
mod hydrated;
mod impact;
mod invariants;
mod journal;
mod layout;
mod lifecycle;
mod marks;
mod narrow;
mod node;
mod obligation;
mod ordered_set;
mod paged;
mod produced;
mod reads;
mod rebind;
mod recorded;
mod regions;
mod report;
mod schedule;
mod schema;
mod settle;
mod settled;
mod settled_acyclic;
mod shadowed;
mod slot;
mod source;
mod stage;
mod staging;
mod standing;
mod storage;
mod wave;

use std::sync::Arc;

use worth_id::Stamp;
use worth_ptree::{CountAndMaxStamp, HeapNodeStore, NodeStore, PTree, RegionLaw};

pub use batch::{Batch, RowChange};
pub use bounds::{GraphKey, GraphRow, GraphStore, GraphValue};
pub use dependency::RangeKeys;
pub use explain::{Cause, Explanation, ReadRole, Reading};
pub use impact::{CausalBudget, Impact, ImpactSeed};
pub use layout::SourceLayout;
pub use node::{
    EvaluationMode, External, History, NodeId, NodeSpec, Pure, Settlement, Signal, SignalFamily,
};
pub use obligation::{
    AsyncPolicy, AttemptId, Backoff, Command, Completion, CompletionToken, ObligationParts, Phase,
    RetryLimit, RetryPolicy, Serving, Supersede,
};
pub use reads::{OutsidePhase, Pending, Reads, ReadsClear};
pub use regions::NoRegions;
pub use report::{Invalidation, InvalidationCost, SettleReport};
pub use settled::{SettledNode, SettledOutput, SettledParts, SettledRead, SettledShape};
pub use source::SourceId;
pub use stage::EvaluatedWave;
pub use storage::{extend_cone_with_store, EdgeDelta, EdgeSeed, EdgeStore};

use crate::graph::branch::Branch;

use crate::graph::schema::{GraphSchema, Kind};
use crate::graph::slot::Slot;
use crate::graph::source::SourceState;
use crate::{Error, StoreFault};

/// A graph of inputs, keyed row sources and derived nodes over values `V`,
/// reading rows `R` keyed by `K` from snapshots whose nodes live in `N`, and
/// regions of them as the law `G` defines.
///
/// A graph is two halves. Its schema, the nodes and how each computes, is
/// immutable and shared behind an `Arc`. Its branch state, the outputs,
/// recorded reads, marks and obligations, is its own. Cloning forks the
/// graph: the clone shares the schema, every row snapshot and every page of
/// node state, so a fork costs the same whatever the row count, and either
/// side copies a page of node state only when it first writes to it.
pub struct Graph<K, V, R = Stamp, N = HeapNodeStore, G: RegionLaw = NoRegions>
where
    N: NodeStore<K, R, CountAndMaxStamp>,
{
    pub(crate) schema: Arc<GraphSchema<K, V, R, N, G>>,
    pub(crate) branch: Branch<K, V, R, N, G>,
    inspecting: bool,
}

impl<K, V, R, N, G: RegionLaw> Clone for Graph<K, V, R, N, G>
where
    K: Clone,
    V: Clone,
    N: NodeStore<K, R, CountAndMaxStamp> + Clone,
{
    fn clone(&self) -> Self {
        Self {
            schema: Arc::clone(&self.schema),
            branch: self.branch.clone(),
            inspecting: self.inspecting,
        }
    }
}

impl<K: GraphKey, V: GraphValue, R: GraphRow, N: GraphStore<K, R>, G: RegionLaw> Default
    for Graph<K, V, R, N, G>
{
    fn default() -> Self {
        Self::new()
    }
}

impl<K: GraphKey, V: GraphValue, R: GraphRow, N: GraphStore<K, R>, G: RegionLaw>
    Graph<K, V, R, N, G>
{
    /// An empty graph at revision [`Stamp::ZERO`] and clock
    /// [`Tick::ZERO`](crate::Tick::ZERO).
    pub fn new() -> Self {
        Self {
            schema: Arc::new(GraphSchema::new()),
            branch: Branch::new(),
            inspecting: false,
        }
    }

    /// Mark this private fork as a dependency inspection. Computations can
    /// record incomplete inputs for disclosure without publishing a value.
    /// This fork must never be used for publication.
    pub fn inspect_dependencies(&mut self) {
        self.inspecting = true;
    }

    pub fn add_input(&mut self, value: V) -> Result<NodeId, Error> {
        let slot = Slot::new(Some(value), true);
        self.push(Kind::Input, slot)
    }

    /// Adds a derived node. It has no output until it first settles.
    pub fn add(&mut self, spec: impl Into<NodeSpec<K, V, R, N, G>>) -> Result<NodeId, Error> {
        self.add_derived(spec.into().0.ok_or(Error::DuplicateGate)?)
    }

    fn add_derived(&mut self, derived: SignalFamily<K, V, R, N, G>) -> Result<NodeId, Error> {
        if let Some((node, _)) = derived.predicate {
            self.check(node)?;
        }
        if let Some(node::Timing::At(node, _)) = derived.temporal {
            self.check(node)?;
        }
        self.admit_produces(&derived.produces)?;
        let produces = Arc::clone(&derived.produces);
        let eager = derived.settlement == Settlement::Eager;
        let policy = derived.asynchronous;
        let slot = Slot::new(None, false);
        let node = self.push(Kind::Derived(derived), slot)?;
        if let Some(policy) = policy {
            Arc::make_mut(&mut self.branch.obligations).register(node, policy);
        }
        self.branch.marks.set(node.index(), true);
        self.branch.frontier.push(node.index());
        if eager {
            self.branch.eager_marked.insert(node.index());
        }
        self.register_produces(node.index(), &produces);
        Ok(node)
    }

    /// Adds a keyed source whose rows are `rows` as they stand, each key
    /// its own entry: the caller's tree, shared, never copied. Later
    /// commits replace the snapshot through [`Batch::rows`]. Refuses rows
    /// stamped after the graph's revision; commit the rows' stamp first.
    pub fn add_source(
        &mut self,
        rows: PTree<K, R, CountAndMaxStamp, N>,
    ) -> Result<SourceId, Error> {
        self.add_source_with(rows, SourceLayout::whole())
    }

    /// [`Graph::add_source`] with keys sitting in the tree as `layout`
    /// says: a read, a change and a produced key each name one key, and
    /// several keys may share one entry.
    pub fn add_source_with(
        &mut self,
        rows: PTree<K, R, CountAndMaxStamp, N>,
        layout: SourceLayout<K, R>,
    ) -> Result<SourceId, Error> {
        let source = SourceId::new(self.schema.sources);
        if rows
            .summary()
            .max_stamp()
            .is_some_and(|newest| newest > self.branch.revision)
        {
            return Err(Error::SnapshotMismatch { source });
        }
        Arc::make_mut(&mut self.schema).sources += 1;
        self.branch.sources.push(SourceState::new(rows, layout));
        Ok(source)
    }

    /// The current output of `node`, settling it and whatever it reads
    /// first. A pull can establish demand, but only the next
    /// [`Graph::settle_eager`] issues attempts. A row read that fails refuses the call and
    /// leaves every node as it was.
    pub fn get(
        &mut self,
        node: NodeId,
        work: &worth_exec::Work,
    ) -> Result<Option<&V>, StoreFault<N::Error>> {
        self.check(node)?;
        let mut report = SettleReport::default();
        let savepoint = self.savepoint();
        let result = self.with_scratch(|graph, buffers| {
            graph.pull(node.index(), work, &mut report, &mut buffers.stack)?;
            // A partial pull cannot know the final set of eager readers.
            if graph.branch.eager_marked.is_empty() {
                graph.settle_waits(None)?;
            }
            Ok(())
        });
        let result = self.conclude(savepoint, result);
        result?;
        self.assert_structure();
        Ok(self.peek(node)?)
    }
}
