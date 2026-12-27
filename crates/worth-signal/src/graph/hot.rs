//! The per-node fields scheduling touches on every pass, kept apart from
//! the cold slot (output, anchor, reads, gate and lifecycle metadata) in
//! their own pages: verifying a read, pushing a change and ordering the
//! frontier read only these small entries. Marks live beside them in their
//! own verified pages.

use worth_id::Stamp;
use worth_ptree::RegionLaw;

use crate::graph::bounds::{GraphKey, GraphRow, GraphStore, GraphValue};
use crate::graph::Graph;

/// When a node's output last changed: exactly, and beyond its tolerance.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct ChangeStamps {
    pub(super) exact: Stamp,
    pub(super) tolerant: Stamp,
}

impl ChangeStamps {
    pub(super) fn at(stamp: Stamp) -> Self {
        Self {
            exact: stamp,
            tolerant: stamp,
        }
    }
}

/// Which of a node's change stamps came with its output from hydration, and
/// so name the output a reader settled in the same history saw. A stamp set
/// here does not: the graph that settled the reader may have changed the
/// output at the same revision to another value. None does by default.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) struct Brought {
    pub(super) exact: bool,
    pub(super) tolerant: bool,
}

impl Brought {
    pub(super) const WHOLE: Self = Self {
        exact: true,
        tolerant: true,
    };
}

/// One node's scheduling state.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Hot {
    pub(super) stamps: ChangeStamps,
    pub(super) brought: Brought,
    /// Advisory: at least one more than the height of every node this node
    /// was once found waiting on. Raised only when an evaluation is blocked
    /// on a dirty upstream node, never recomputed for a cone, so a wrong
    /// height costs one pull and never a wrong output.
    pub(super) height: u32,
    /// A dirty lazy node whose dependents the frontier already reached:
    /// nothing evaluates it eagerly, so its dirtiness was pushed on once
    /// and stands until it settles.
    pub(super) forwarded: bool,
}

impl Hot {
    pub(super) fn new(stamp: Stamp) -> Self {
        Self {
            stamps: ChangeStamps::at(stamp),
            brought: Brought::default(),
            height: 0,
            forwarded: false,
        }
    }
}

impl<K: GraphKey, V: GraphValue, R: GraphRow, N: GraphStore<K, R>, G: RegionLaw>
    Graph<K, V, R, N, G>
{
    /// When `node`'s output last changed. Every node has an entry; one past
    /// the end reads as changed now, which only makes its readers evaluate.
    pub(super) fn stamps(&self, node: usize) -> ChangeStamps {
        self.branch
            .hot
            .get(node)
            .map_or(ChangeStamps::at(self.branch.revision), |hot| hot.stamps)
    }

    pub(super) fn brought(&self, node: usize) -> Brought {
        self.branch
            .hot
            .get(node)
            .map_or(Brought::default(), |hot| hot.brought)
    }

    pub(super) fn height(&self, node: usize) -> u32 {
        self.branch.hot.get(node).map_or(0, |hot| hot.height)
    }

    pub(super) fn forwarded(&self, node: usize) -> bool {
        self.branch.hot.get(node).is_some_and(|hot| hot.forwarded)
    }

    /// Raises `node` above `upstream`, which it was found waiting on. A
    /// refused settlement puts the height back with the rest of the node.
    /// No acyclic graph needs a height past its node count, so heights stop
    /// there: edges that flip direction back and forth cannot raise them
    /// without bound.
    pub(super) fn raise_height(&mut self, node: usize, upstream: usize) {
        let ceiling = u32::try_from(self.branch.slots.len()).unwrap_or(u32::MAX);
        let floor = self.height(upstream).saturating_add(1).min(ceiling);
        if self.height(node) >= floor {
            return;
        }
        self.touch(node);
        if let Some(hot) = self.branch.hot.get_mut(node) {
            hot.height = floor;
        }
    }

    /// Sets `node`'s forwarded flag, copying nothing if it already is.
    pub(super) fn set_forwarded(&mut self, node: usize, forwarded: bool) {
        if self.forwarded(node) != forwarded
            && let Some(hot) = self.branch.hot.get_mut(node)
        {
            hot.forwarded = forwarded;
        }
    }
}
