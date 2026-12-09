//! The derived-value graph: inputs, keyed sources, derived nodes, and the
//! machinery that keeps them current.
//!
//! A commit applies one atomic [`Batch`] of writes under a new stamp and
//! marks the dirty cone through the reverse indexes and the verified cone
//! walk. Nothing evaluates then. [`Graph::settle_eager`] brings eager nodes
//! up to date in topological waves, each run through
//! [`Work::map_ordered`]; [`Graph::get`] brings one node up to date on
//! demand. Either way a node evaluates only after every node it reads has
//! settled, so no evaluation ever sees a mix of old and new inputs.
//!
//! Async nodes live in the same graph. Settling one recomputes its request
//! and keeps its obligation in step with who reads it; the host is told what
//! to start and cancel through [`SettleReport::commands`] and reports how
//! attempts end through [`Batch::complete`].

mod apply;
mod aspect;
mod asynchronous;
mod batch;
mod dependency;
mod edges;
mod evaluate;
mod explain;
mod invariants;
mod memo;
mod node;
mod reads;
mod report;
mod settle;
mod slot;
mod source;

use std::collections::BTreeSet;

use worth_exec::Work;
use worth_id::{SchemaAspectId, Stamp};

pub use aspect::AspectMask;
pub use batch::Batch;
pub use explain::{Cause, Explanation, Reading};
pub use memo::{RecipeId, TierTwoCache};
pub use node::{
    AsyncNode, Condition, EvaluationMode, FreshNode, HistoryNode, NodeId, NodeSpec, Settlement,
};
pub use reads::{Pending, Reads};
pub use report::{Invalidation, InvalidationCost, SettleReport};
pub use source::SourceId;

use crate::graph::aspect::AspectInterner;
use crate::graph::node::Derived;
use crate::graph::slot::{Kind, Slot};
use crate::graph::source::Source;
use crate::kernel::MAX_NODES;
use crate::obligation::ObligationTable;
use crate::time::Tick;
use crate::Error;

/// A graph of inputs, keyed row sources and derived nodes over values `V`,
/// with rows keyed by `K`.
///
/// Cloning forks the graph: the clone shares every computation, row tree and
/// memo entry, and evolves independently.
#[derive(Clone)]
pub struct Graph<K, V> {
    pub(crate) nodes: Vec<Slot<K, V>>,
    /// For each node, the nodes whose last evaluation read it, once each.
    pub(crate) dependents: Vec<Vec<usize>>,
    pub(crate) subscribed: Vec<bool>,
    /// The dirty cone: nodes that may have changed since they settled.
    pub(crate) marks: Vec<bool>,
    pub(crate) eager_marked: BTreeSet<usize>,
    pub(crate) sources: Vec<Source<K, V>>,
    pub(crate) revision: Stamp,
    pub(crate) clock: Tick,
    pub(crate) wakes: BTreeSet<(Tick, usize)>,
    aspects: AspectInterner,
    pub(crate) cache: Option<TierTwoCache<K, V>>,
    pub(crate) obligations: ObligationTable<V>,
    pub(crate) scratch: Scratch,
}

/// Buffers settlement reuses from call to call, empty between calls.
#[derive(Clone, Default)]
pub(crate) struct Scratch {
    pub(crate) seeds: Vec<usize>,
    pub(crate) ready: Vec<usize>,
    pub(crate) settled: Vec<usize>,
    pub(crate) stack: Vec<usize>,
}

impl<K, V> Default for Graph<K, V>
where
    K: Ord + Clone + Send + Sync,
    V: Clone + PartialEq + Send + Sync,
{
    fn default() -> Self {
        Self::new()
    }
}

impl<K, V> Graph<K, V>
where
    K: Ord + Clone + Send + Sync,
    V: Clone + PartialEq + Send + Sync,
{
    /// An empty graph at revision [`Stamp::ZERO`] and clock [`Tick::ZERO`].
    pub fn new() -> Self {
        Self {
            nodes: Vec::new(),
            dependents: Vec::new(),
            subscribed: Vec::new(),
            marks: Vec::new(),
            eager_marked: BTreeSet::new(),
            sources: Vec::new(),
            revision: Stamp::ZERO,
            clock: Tick::ZERO,
            wakes: BTreeSet::new(),
            aspects: AspectInterner::default(),
            cache: None,
            obligations: ObligationTable::new(),
            scratch: Scratch::default(),
        }
    }

    /// An empty graph whose memoized fresh nodes consult and fill `cache`.
    pub fn with_cache(cache: TierTwoCache<K, V>) -> Self {
        Self {
            cache: Some(cache),
            ..Self::new()
        }
    }

    /// The Tier-2 memo this graph consults, as it stands now.
    pub fn cache(&self) -> Option<&TierTwoCache<K, V>> {
        self.cache.as_ref()
    }

    pub fn add_input(&mut self, value: V) -> Result<NodeId, Error> {
        self.push(Slot::new(Kind::Input, Some(value), self.revision))
    }

    /// Adds a derived node. It has no output until it first settles.
    pub fn add(&mut self, spec: impl Into<NodeSpec<K, V>>) -> Result<NodeId, Error> {
        self.add_derived(spec.into().0)
    }

    fn add_derived(&mut self, derived: Derived<K, V>) -> Result<NodeId, Error> {
        if let Some(Condition::When { node, .. }) = derived.condition {
            self.slot(node)?;
        }
        let eager = derived.settlement == Settlement::Eager;
        let policy = derived.asynchronous;
        let node = self.push(Slot::new(Kind::Derived(derived), None, self.revision))?;
        if let Some(policy) = policy {
            self.obligations.register(node.index(), policy);
        }
        self.marks[node.index()] = true;
        if eager {
            self.eager_marked.insert(node.index());
        }
        Ok(node)
    }

    fn push(&mut self, slot: Slot<K, V>) -> Result<NodeId, Error> {
        if self.nodes.len() >= MAX_NODES {
            return Err(Error::NodeLimit { limit: MAX_NODES });
        }
        self.nodes.push(slot);
        self.dependents.push(Vec::new());
        self.subscribed.push(false);
        self.marks.push(false);
        Ok(NodeId::new(self.nodes.len() - 1))
    }

    pub fn add_source(&mut self) -> SourceId {
        self.sources.push(Source::new());
        SourceId::new(self.sources.len() - 1)
    }

    /// The mask of one schema aspect, interning it on first sight.
    pub fn aspect(&mut self, aspect: SchemaAspectId) -> Result<AspectMask, Error> {
        self.aspects.intern(aspect)
    }

    /// Asks for a wake whenever `node` may have changed: every commit whose
    /// dirty cone reaches it lists it in [`Invalidation::woken`].
    pub fn subscribe(&mut self, node: NodeId) -> Result<(), Error> {
        self.slot(node)?;
        self.subscribed[node.index()] = true;
        Ok(())
    }

    pub fn unsubscribe(&mut self, node: NodeId) -> Result<(), Error> {
        self.slot(node)?;
        self.subscribed[node.index()] = false;
        Ok(())
    }

    /// The stamp of the last commit.
    pub fn revision(&self) -> Stamp {
        self.revision
    }

    /// The clock as the last commit advanced it.
    pub fn clock(&self) -> Tick {
        self.clock
    }

    /// The earliest tick at which a gated node asked to be evaluated again.
    pub fn next_wake(&self) -> Option<Tick> {
        self.wakes.first().map(|(tick, _)| *tick)
    }

    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    /// Whether `node` is up to date at the current revision.
    pub fn is_current(&self, node: NodeId) -> Result<bool, Error> {
        self.slot(node)?;
        Ok(!self.marks[node.index()])
    }

    /// The output `node` last settled to, current or not.
    pub fn peek(&self, node: NodeId) -> Result<Option<&V>, Error> {
        Ok(self.slot(node)?.value.as_ref())
    }

    /// `None` for an input.
    pub fn mode(&self, node: NodeId) -> Result<Option<EvaluationMode>, Error> {
        Ok(self.slot(node)?.derived().map(Derived::mode))
    }

    /// The current row at `key` of `source`.
    pub fn row(&self, source: SourceId, key: &K) -> Result<Option<V>, Error> {
        let rows = &self
            .sources
            .get(source.index())
            .ok_or(Error::UnknownSource { source })?
            .rows;
        let Ok(row) = rows.get(key);
        Ok(row.map(|row| row.value.clone()))
    }

    /// The current output of `node`, settling it and whatever it reads
    /// first. Commands this owes the host are reported by the next
    /// [`Graph::settle_eager`].
    pub fn get(&mut self, node: NodeId, work: &Work) -> Result<Option<&V>, Error> {
        self.slot(node)?;
        let mut report = SettleReport::default();
        let mut settled = std::mem::take(&mut self.scratch.settled);
        let result = self.pull(node.index(), work, &mut report, &mut settled);
        settled.clear();
        self.scratch.settled = settled;
        result?;
        self.assert_structure();
        Ok(self.nodes[node.index()].value.as_ref())
    }

    pub(crate) fn slot(&self, node: NodeId) -> Result<&Slot<K, V>, Error> {
        self.nodes
            .get(node.index())
            .ok_or(Error::UnknownNode { node })
    }
}
