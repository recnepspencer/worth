//! What a commit invalidated and what a settlement did.

use worth_id::Stamp;
use worth_ptree::RegionLaw;

use crate::graph::node::NodeId;
use crate::graph::obligation::Command;
use crate::graph::regions::{CrossedRead, NoRegions};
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
    pub(super) fn from_fuel(fuel: &ConeFuel) -> Self {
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
pub struct Invalidation<G: RegionLaw = NoRegions> {
    pub(crate) stamp: Stamp,
    pub(crate) entered: Vec<NodeId>,
    pub(crate) woken: Vec<NodeId>,
    pub(crate) crossed: Vec<CrossedRead<G>>,
    pub(crate) cost: InvalidationCost,
}

impl<G: RegionLaw> Invalidation<G> {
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

    /// Every region read a crossing reached, by node and then read order.
    /// Each reader recomputes when next settled, dirty before or not.
    pub fn crossed(&self) -> impl Iterator<Item = (NodeId, &G::Region)> {
        self.crossed.iter().map(|(node, region)| (*node, &**region))
    }

    pub fn cost(&self) -> InvalidationCost {
        self.cost
    }
}

/// What bringing nodes up to date did, and what it owes the host.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SettleReport<V> {
    pub(crate) waits: Vec<(NodeId, NodeId)>,
    pub(crate) verified: u64,
    pub(crate) swept: u64,
    pub(crate) evaluated: u64,
    pub(crate) cut_off: Vec<NodeId>,
    pub(crate) held: u64,
    pub(crate) range_checks: u64,
    pub(crate) changed: Vec<NodeId>,
    pub(crate) commands: Vec<Command<V>>,
}

impl<V> Default for SettleReport<V> {
    fn default() -> Self {
        Self {
            waits: Vec::new(),
            verified: 0,
            swept: 0,
            evaluated: 0,
            cut_off: Vec::new(),
            held: 0,
            range_checks: 0,
            changed: Vec::new(),
            commands: Vec::new(),
        }
    }
}

impl<V> SettleReport<V> {
    /// (Reader, upstream) pairs left pending by a partial host wave.
    /// Includes waits encountered while verifying retained dependencies.
    pub fn waits(&self) -> &[(NodeId, NodeId)] {
        &self.waits
    }

    /// Nodes a change reached that were found clean without evaluating:
    /// every dependency held.
    pub fn verified(&self) -> u64 {
        self.verified
    }

    /// Dirty nodes no change reached, cleared without evaluating: every
    /// node they read settled unchanged, so nothing about them was looked
    /// at again.
    pub fn swept(&self) -> u64 {
        self.swept
    }

    /// Nodes whose computation ran.
    pub fn evaluated(&self) -> u64 {
        self.evaluated
    }

    /// Recomputed nodes whose output was unchanged, so nothing below reran.
    pub fn cut_off(&self) -> u64 {
        worth_id::usize_to_u64(self.cut_off.len())
    }

    /// Equal recomputations in settlement order, for structural accounting.
    pub fn cut_off_nodes(&self) -> &[NodeId] {
        &self.cut_off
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

    /// Cancellations since the last handoff, followed by starts in node
    /// order for the settled requests and final readers.
    pub fn commands(&self) -> &[Command<V>] {
        &self.commands
    }
}
