//! The state one branch of a graph owns: everything that diverges when a
//! graph is forked. Each part is cheap to fork: per-node slots live in
//! shared pages, the reverse indexes and obligations behind `Arc`s copied
//! on first write, row snapshots and range indexes in persistent trees, and
//! the per-node flags in flat vectors.

use std::collections::BTreeSet;
use std::sync::Arc;

use worth_id::Stamp;
use worth_ptree::{CountAndMaxStamp, NodeStore};

use crate::graph::journal::Undo;
use crate::graph::memo::TierTwoCache;
use crate::graph::paged::Paged;
use crate::graph::slot::Slot;
use crate::graph::source::SourceState;
use crate::obligation::ObligationTable;
use crate::time::Tick;

pub(crate) struct Branch<K, V, R, N>
where
    N: NodeStore<K, R, CountAndMaxStamp>,
{
    pub(crate) slots: Paged<Slot<K, V>>,
    /// For each node, the nodes whose last evaluation read it, once each.
    pub(crate) dependents: Arc<Vec<Vec<usize>>>,
    pub(crate) subscribed: Vec<bool>,
    /// The dirty cone: nodes that may have changed since they settled.
    pub(crate) marks: Vec<bool>,
    pub(crate) eager_marked: BTreeSet<usize>,
    pub(crate) sources: Vec<SourceState<K, R, N>>,
    pub(crate) revision: Stamp,
    pub(crate) clock: Tick,
    pub(crate) wakes: BTreeSet<(Tick, usize)>,
    pub(crate) cache: Option<TierTwoCache<K, V, R>>,
    pub(crate) obligations: Arc<ObligationTable<V>>,
    pub(crate) scratch: Scratch<K, V>,
}

impl<K, V, R, N> Clone for Branch<K, V, R, N>
where
    K: Clone,
    V: Clone,
    N: NodeStore<K, R, CountAndMaxStamp> + Clone,
{
    fn clone(&self) -> Self {
        Self {
            slots: self.slots.clone(),
            dependents: Arc::clone(&self.dependents),
            subscribed: self.subscribed.clone(),
            marks: self.marks.clone(),
            eager_marked: self.eager_marked.clone(),
            sources: self.sources.clone(),
            revision: self.revision,
            clock: self.clock,
            wakes: self.wakes.clone(),
            cache: self.cache.clone(),
            obligations: Arc::clone(&self.obligations),
            scratch: Scratch::default(),
        }
    }
}

impl<K, V: Clone, R, N: NodeStore<K, R, CountAndMaxStamp>> Branch<K, V, R, N> {
    pub(crate) fn new(cache: Option<TierTwoCache<K, V, R>>) -> Self {
        Self {
            slots: Paged::default(),
            dependents: Arc::new(Vec::new()),
            subscribed: Vec::new(),
            marks: Vec::new(),
            eager_marked: BTreeSet::new(),
            sources: Vec::new(),
            revision: Stamp::ZERO,
            clock: Tick::ZERO,
            wakes: BTreeSet::new(),
            cache,
            obligations: Arc::new(ObligationTable::new()),
            scratch: Scratch::default(),
        }
    }
}

/// Buffers settlement reuses from call to call, empty between calls. A
/// fork starts with its own empty buffers.
pub(crate) struct Scratch<K, V> {
    pub(crate) seeds: Vec<usize>,
    pub(crate) ready: Vec<usize>,
    pub(crate) settled: Vec<usize>,
    pub(crate) stack: Vec<usize>,
    /// While a settlement runs: each node as it stood before the
    /// settlement first changed it, in change order.
    pub(crate) undo: Vec<Undo<K, V>>,
    pub(crate) journaling: bool,
}

impl<K, V> Default for Scratch<K, V> {
    fn default() -> Self {
        Self {
            seeds: Vec::new(),
            ready: Vec::new(),
            settled: Vec::new(),
            stack: Vec::new(),
            undo: Vec::new(),
            journaling: false,
        }
    }
}
