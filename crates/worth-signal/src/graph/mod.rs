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
//! fails to load refuses the call with [`Error::SourceRead`] and leaves the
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
mod aspect;
mod asynchronous;
mod batch;
mod branch;
mod commit;
mod dependency;
mod dependents;
mod edges;
mod evaluate;
mod explain;
mod flags;
mod hydrate;
mod hydrated;
mod invariants;
mod journal;
mod key_readers;
mod lifecycle;
mod marks;
mod memo;
mod narrow;
mod node;
mod obligation;
mod ordered_set;
mod paged;
mod reads;
mod rebind;
mod report;
mod schema;
mod settle;
mod settled;
mod settled_acyclic;
mod slot;
mod source;
mod staging;

use std::sync::Arc;

use worth_id::Stamp;
use worth_ptree::{CountAndMaxStamp, HeapNodeStore, NodeStore, PTree, Stamped};

pub use aspect::AspectMask;
pub use batch::{Batch, RowChange};
pub use explain::{Cause, Explanation, Reading};
pub use memo::{RecipeId, TierTwoCache};
pub use node::{
    AsyncNode, Condition, EvaluationMode, FreshNode, HistoryNode, NodeId, NodeSpec, Settlement,
};
pub use obligation::{
    AsyncPolicy, AttemptId, Backoff, Command, Completion, ObligationParts, Phase, RetryPolicy,
    Serving, Supersede,
};
pub use reads::{Pending, Reads};
pub use report::{Invalidation, InvalidationCost, SettleReport};
pub use settled::{SettledNode, SettledParts, SettledRead, SettledShape};
pub use source::SourceId;

use crate::graph::branch::Branch;
use crate::graph::node::Derived;
use crate::graph::schema::{GraphSchema, Kind};
use crate::graph::slot::Slot;
use crate::graph::source::SourceState;
use crate::Error;

/// A graph of inputs, keyed row sources and derived nodes over values `V`,
/// reading rows `R` keyed by `K` from snapshots whose nodes live in `N`.
///
/// A graph is two halves. Its schema, the nodes and how each computes, is
/// immutable and shared behind an `Arc`. Its branch state, the outputs,
/// recorded reads, marks and obligations, is its own. Cloning forks the
/// graph: the clone shares the schema, every row snapshot and every page of
/// node state, so a fork costs the same whatever the row count, and either
/// side copies a page of node state only when it first writes to it.
pub struct Graph<K, V, R = Stamp, N = HeapNodeStore>
where
    N: NodeStore<K, R, CountAndMaxStamp>,
{
    pub(crate) schema: Arc<GraphSchema<K, V, R, N>>,
    pub(crate) branch: Branch<K, V, R, N>,
}

impl<K, V, R, N> Clone for Graph<K, V, R, N>
where
    K: Clone,
    V: Clone,
    N: NodeStore<K, R, CountAndMaxStamp> + Clone,
{
    fn clone(&self) -> Self {
        Self {
            schema: Arc::clone(&self.schema),
            branch: self.branch.clone(),
        }
    }
}

impl<K, V, R, N> Default for Graph<K, V, R, N>
where
    K: Ord + Clone + Send + Sync,
    V: Clone + PartialEq + Send + Sync,
    R: Stamped + Clone + PartialEq + Send + Sync,
    N: NodeStore<K, R, CountAndMaxStamp, Handle: Send + Sync, Error: Send> + Clone + Send + Sync,
{
    fn default() -> Self {
        Self::new()
    }
}

impl<K, V, R, N> Graph<K, V, R, N>
where
    K: Ord + Clone + Send + Sync,
    V: Clone + PartialEq + Send + Sync,
    R: Stamped + Clone + PartialEq + Send + Sync,
    N: NodeStore<K, R, CountAndMaxStamp, Handle: Send + Sync, Error: Send> + Clone + Send + Sync,
{
    /// An empty graph at revision [`Stamp::ZERO`] and clock
    /// [`Tick::ZERO`](crate::Tick::ZERO).
    pub fn new() -> Self {
        Self {
            schema: Arc::new(GraphSchema::new()),
            branch: Branch::new(None),
        }
    }

    /// An empty graph whose memoized fresh nodes consult and fill `cache`.
    pub fn with_cache(cache: TierTwoCache<K, V, R>) -> Self {
        Self {
            schema: Arc::new(GraphSchema::new()),
            branch: Branch::new(Some(cache)),
        }
    }

    pub fn add_input(&mut self, value: V) -> Result<NodeId, Error<N::Error>> {
        let slot = Slot::new(Some(value), true, self.branch.revision);
        self.push(Kind::Input, slot)
    }

    /// Adds a derived node. It has no output until it first settles.
    pub fn add(
        &mut self,
        spec: impl Into<NodeSpec<K, V, R, N>>,
    ) -> Result<NodeId, Error<N::Error>> {
        self.add_derived(spec.into().0)
    }

    fn add_derived(&mut self, derived: Derived<K, V, R, N>) -> Result<NodeId, Error<N::Error>> {
        if let Some(Condition::When { node, .. }) = derived.condition {
            self.check(node)?;
        }
        let eager = derived.settlement == Settlement::Eager;
        let policy = derived.asynchronous;
        let slot = Slot::new(None, false, self.branch.revision);
        let node = self.push(Kind::Derived(derived), slot)?;
        if let Some(policy) = policy {
            Arc::make_mut(&mut self.branch.obligations).register(node, policy);
        }
        self.branch.marks.set(node.index(), true);
        if eager {
            self.branch.eager_marked.insert(node.index());
        }
        Ok(node)
    }

    /// Adds a keyed source whose rows are `rows` as they stand: the
    /// caller's tree, shared, never copied. Later commits replace the
    /// snapshot through [`Batch::rows`]. Refuses rows stamped after the
    /// graph's revision; commit the rows' stamp first.
    pub fn add_source(
        &mut self,
        rows: PTree<K, R, CountAndMaxStamp, N>,
    ) -> Result<SourceId, Error<N::Error>> {
        let source = SourceId::new(self.schema.sources);
        if rows
            .summary()
            .max_stamp()
            .is_some_and(|newest| newest > self.branch.revision)
        {
            return Err(Error::SnapshotMismatch { source });
        }
        Arc::make_mut(&mut self.schema).sources += 1;
        self.branch.sources.push(SourceState::new(rows));
        Ok(source)
    }

    /// The mask of one schema aspect, interning it on first sight.
    pub fn aspect(
        &mut self,
        aspect: worth_id::SchemaAspectId,
    ) -> Result<AspectMask, Error<N::Error>> {
        match self.schema.aspects.get(aspect) {
            Some(mask) => Ok(mask),
            None => Arc::make_mut(&mut self.schema).intern(aspect),
        }
    }

    /// The current output of `node`, settling it and whatever it reads
    /// first. Commands this owes the host are reported by the next
    /// [`Graph::settle_eager`]. A row read that fails refuses the call and
    /// leaves every node as it was.
    pub fn get(
        &mut self,
        node: NodeId,
        work: &worth_exec::Work,
    ) -> Result<Option<&V>, Error<N::Error>> {
        self.check(node)?;
        let mut report = SettleReport::default();
        let mut settled = std::mem::take(&mut self.branch.scratch.settled);
        let savepoint = self.savepoint();
        let result = self.pull(node.index(), work, &mut report, &mut settled);
        let result = self.conclude(savepoint, result);
        settled.clear();
        self.branch.scratch.settled = settled;
        result?;
        self.assert_structure();
        let slot = self.branch.slots.get(node.index());
        Ok(slot.ok_or(Error::UnknownNode { node })?.value.as_ref())
    }
}
