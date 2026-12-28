//! The state one branch of a graph owns: everything that diverges when a
//! graph is forked, and a fork copies none of it whole. Per-node slots, hot
//! scheduling state, flags and each node's dependents live in shared pages,
//! copied a page, a table and the directory at a time; row snapshots, the
//! produced-key maps, both reverse indexes, obligations, wakes and free
//! slots live in persistent trees copied a path at a time. Only the set of
//! dirty eager nodes and the frontier are copied by a fork, and both are
//! empty once a branch has settled.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use worth_id::Stamp;
use worth_ptree::{CountAndMaxStamp, NodeStore, RegionLaw};

use crate::graph::dependents::Dependents;
use crate::graph::flags::Flags;
use crate::graph::frontier::{Frontier, Levels};
use crate::graph::hot::Hot;
use crate::graph::hydrated::Hydrated;
use crate::graph::journal::Undo;
use crate::graph::marks::Marks;
use crate::graph::ordered_set::OrderedSet;
use crate::graph::paged::Paged;
use crate::graph::slot::Slot;
use crate::graph::source::{ReaderStage, SourceState};

use crate::graph::obligation::ObligationTable;
use crate::time::Tick;

pub(crate) struct Branch<K, V, R, N, G: RegionLaw>
where
    N: NodeStore<K, R, CountAndMaxStamp>,
{
    pub(crate) slots: Paged<Slot<K, V, G>>,
    /// Each node's change stamps and scheduling state, apart from its slot.
    pub(super) hot: Paged<Hot>,
    /// For each node, the nodes whose last evaluation read it, once each.
    pub(crate) dependents: Dependents,
    pub(crate) subscribed: Flags,
    /// The dirty cone: nodes that may have changed since they settled.
    pub(crate) marks: Marks,
    pub(crate) eager_marked: BTreeSet<usize>,
    /// Dirty nodes a change has reached since the last eager settlement.
    pub(super) frontier: Frontier,
    pub(crate) sources: Vec<SourceState<K, R, N, G>>,
    pub(crate) revision: Stamp,
    pub(crate) clock: Tick,
    pub(crate) wakes: OrderedSet<(Tick, usize)>,
    pub(crate) obligations: Arc<ObligationTable<V>>,
    /// Slots removals vacated, for the next nodes declared.
    pub(crate) free: OrderedSet<usize>,
    /// Nodes declared and not removed.
    pub(crate) live: usize,
    pub(crate) hydrated: Hydrated,
    pub(crate) scratch: Scratch<K, V, G>,
}

impl<K, V, R, N, G: RegionLaw> Clone for Branch<K, V, R, N, G>
where
    K: Clone,
    V: Clone,
    N: NodeStore<K, R, CountAndMaxStamp> + Clone,
{
    fn clone(&self) -> Self {
        Self {
            slots: self.slots.clone(),
            hot: self.hot.clone(),
            dependents: self.dependents.clone(),
            subscribed: self.subscribed.clone(),
            marks: self.marks.clone(),
            eager_marked: self.eager_marked.clone(),
            frontier: self.frontier.clone(),
            sources: self.sources.clone(),
            revision: self.revision,
            clock: self.clock,
            wakes: self.wakes.clone(),
            obligations: Arc::clone(&self.obligations),
            free: self.free.clone(),
            live: self.live,
            hydrated: self.hydrated.clone(),
            scratch: Scratch::default(),
        }
    }
}

impl<K, V: Clone, R, N: NodeStore<K, R, CountAndMaxStamp>, G: RegionLaw> Branch<K, V, R, N, G> {
    pub(crate) fn new() -> Self {
        Self {
            slots: Paged::default(),
            hot: Paged::default(),
            dependents: Dependents::default(),
            subscribed: Flags::default(),
            marks: Marks::default(),
            eager_marked: BTreeSet::new(),
            frontier: Frontier::default(),
            sources: Vec::new(),
            revision: Stamp::ZERO,
            clock: Tick::ZERO,
            wakes: OrderedSet::new(),
            obligations: Arc::new(ObligationTable::new()),
            free: OrderedSet::new(),
            live: 0,
            hydrated: Hydrated::default(),
            scratch: Scratch::default(),
        }
    }
}

/// What settlement keeps from call to call. A fork starts with its own
/// empty scratch.
pub(crate) struct Scratch<K, V, G: RegionLaw> {
    pub(crate) seeds: Vec<usize>,
    pub(super) refreshed: Vec<usize>,
    pub(super) registration_wakes: Option<Vec<super::NodeId>>,
    // A fork has independent scratch, even at an identical revision.
    pub(super) wave_snapshot: std::sync::OnceLock<Arc<()>>,
    pub(super) wave_owner: std::sync::OnceLock<Arc<()>>,
    pub(super) unbound: Option<std::sync::Mutex<BTreeSet<(K, super::NodeId)>>>,
    pub(crate) buffers: Buffers,
    /// While a settlement runs: each node as it stood before the
    /// settlement first changed it, in change order.
    pub(crate) undo: Vec<Undo<K, V, G>>,
    pub(crate) journaling: bool,
    /// Reverse source indexes are queried between settlements. Node
    /// dependents, used during settlement itself, still change immediately.
    pub(super) readers: BTreeMap<usize, ReaderStage<K, G>>,
}

impl<K, V, G: RegionLaw> Default for Scratch<K, V, G> {
    fn default() -> Self {
        Self {
            seeds: Vec::new(),
            refreshed: Vec::new(),
            registration_wakes: None,
            wave_snapshot: Default::default(),
            wave_owner: Default::default(),
            unbound: None,
            buffers: Buffers::default(),
            undo: Vec::new(),
            journaling: false,
            readers: BTreeMap::new(),
        }
    }
}

/// The buffers one settlement works in, empty between settlements and
/// keeping their capacity, so a warm settlement allocates none of them.
#[derive(Default)]
pub(crate) struct Buffers {
    /// The level of the frontier being evaluated.
    pub(crate) ready: Vec<usize>,
    /// The nodes being pulled, or being swept.
    pub(crate) stack: Vec<usize>,
    pub(super) levels: Levels,
}

impl Buffers {
    pub(crate) fn clear(&mut self) {
        self.ready.clear();
        self.stack.clear();
        self.levels.clear();
    }
}
