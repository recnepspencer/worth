//! What a commit invalidated and what a settlement did.

use worth_id::Stamp;

use crate::graph::node::NodeId;
use crate::kernel::ConeFuel;

/// The work one invalidation cost, each kind counted on its own: reverse
/// index hits, nodes entering the dirty cone, dependent edges followed, and
/// subscribed nodes owed a wake.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct InvalidationCost {
    index: u64,
    nodes: u64,
    edges: u64,
    callbacks: u64,
}

impl InvalidationCost {
    pub(crate) fn from_fuel(fuel: &ConeFuel) -> Self {
        Self {
            index: fuel.index,
            nodes: fuel.nodes,
            edges: fuel.edges,
            callbacks: fuel.callbacks,
        }
    }

    pub fn index(&self) -> u64 {
        self.index
    }

    pub fn nodes(&self) -> u64 {
        self.nodes
    }

    pub fn edges(&self) -> u64 {
        self.edges
    }

    pub fn callbacks(&self) -> u64 {
        self.callbacks
    }
}

/// What one commit invalidated. The nodes it lists may have changed; none
/// has been evaluated yet.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Invalidation {
    pub(crate) stamp: Stamp,
    pub(crate) entered: Vec<NodeId>,
    pub(crate) woken: Vec<NodeId>,
    pub(crate) cost: InvalidationCost,
}

impl Invalidation {
    pub fn stamp(&self) -> Stamp {
        self.stamp
    }

    /// Nodes that entered the dirty cone, in walk order.
    pub fn entered(&self) -> &[NodeId] {
        &self.entered
    }

    /// Subscribed nodes among them, owed one wake each.
    pub fn woken(&self) -> &[NodeId] {
        &self.woken
    }

    pub fn cost(&self) -> InvalidationCost {
        self.cost
    }
}

/// What bringing nodes up to date did.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct SettleReport {
    pub(crate) verified: u64,
    pub(crate) evaluated: u64,
    pub(crate) memo_hits: u64,
    pub(crate) cut_off: u64,
    pub(crate) held: u64,
    pub(crate) range_checks: u64,
    pub(crate) changed: Vec<NodeId>,
}

impl SettleReport {
    /// Nodes found clean without evaluating: every dependency held.
    pub fn verified(&self) -> u64 {
        self.verified
    }

    /// Nodes whose computation ran.
    pub fn evaluated(&self) -> u64 {
        self.evaluated
    }

    /// Nodes whose output came from the Tier-2 memo instead.
    pub fn memo_hits(&self) -> u64 {
        self.memo_hits
    }

    /// Recomputed nodes whose output was unchanged, so nothing below reran.
    pub fn cut_off(&self) -> u64 {
        self.cut_off
    }

    /// Gated nodes that kept their output.
    pub fn held(&self) -> u64 {
        self.held
    }

    /// Range dependencies checked against their range summary.
    pub fn range_checks(&self) -> u64 {
        self.range_checks
    }

    /// Nodes whose output changed, in settlement order.
    pub fn changed(&self) -> &[NodeId] {
        &self.changed
    }
}
