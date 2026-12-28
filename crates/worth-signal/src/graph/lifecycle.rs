//! Nodes joining and leaving one branch. A removal vacates its slot under a
//! new generation and the next node declared reuses it, so a removed node's
//! id is refused rather than taken for whatever replaced it. Both change
//! only the branch doing them: it takes its own copy of the schema and of
//! each per-node page or path it writes, and a fork keeps the node.

use std::collections::BTreeSet;
use std::sync::Arc;
use worth_ptree::RegionLaw;

use crate::graph::bounds::{GraphKey, GraphRow, GraphStore, GraphValue};
use crate::graph::hot::Hot;
use crate::graph::node::NodeId;
use crate::graph::schema::Kind;
use crate::graph::slot::Slot;
use crate::graph::Graph;
use crate::kernel::MAX_NODES;
use crate::Error;

impl<K: GraphKey, V: GraphValue, R: GraphRow, N: GraphStore<K, R>, G: RegionLaw>
    Graph<K, V, R, N, G>
{
    /// The id of the node now in slot `node`. Every slot index the graph
    /// holds has a slot; an index past the end would name generation 0,
    /// which [`check`](Self::check) refuses.
    pub(crate) fn id(&self, node: usize) -> NodeId {
        let generation = self
            .branch
            .slots
            .get(node)
            .map_or(0, |slot| slot.generation);
        NodeId::new(node, generation)
    }

    /// The id the next node declared will take.
    pub(super) fn next_id(&self) -> NodeId {
        match self.branch.free.first() {
            Some(node) => self.id(node),
            None => NodeId::new(self.branch.slots.len(), 0),
        }
    }

    /// Refuses a node this graph does not have: one it never returned, or
    /// one it has since removed.
    pub(crate) fn check(&self, node: NodeId) -> Result<(), Error> {
        match self.branch.slots.get(node.index()) {
            Some(slot) if slot.generation == node.generation() && !slot.vacated => Ok(()),
            _ => Err(Error::UnknownNode { node }),
        }
    }

    /// Declares `kind` with branch state `slot` in the lowest vacated slot,
    /// or a new one.
    pub(crate) fn push(
        &mut self,
        kind: Kind<K, V, R, N, G>,
        mut slot: Slot<K, V, G>,
    ) -> Result<NodeId, Error> {
        let eager = kind.is_eager();
        let hot = Hot::new(self.branch.revision);
        let node = match self.branch.free.first() {
            Some(node) => {
                self.branch.free.remove(node);
                self.branch.marks.declare(node, eager);
                if let Some(vacated) = self.branch.hot.get_mut(node) {
                    *vacated = hot;
                }
                // A free slot is a vacated one: its slot and kind exist.
                if let Some(vacated) = self.branch.slots.get_mut(node) {
                    slot.generation = vacated.generation;
                    *vacated = slot;
                }
                if let Some(declared) = Arc::make_mut(&mut self.schema).kinds.get_mut(node) {
                    *declared = kind;
                }
                node
            }
            None => {
                if self.branch.slots.len() >= MAX_NODES {
                    return Err(Error::NodeLimit { limit: MAX_NODES });
                }
                Arc::make_mut(&mut self.schema).kinds.push(kind);
                self.branch.slots.push(slot);
                self.branch.hot.push(hot);
                self.branch.dependents.push_node();
                self.branch.subscribed.push(false);
                self.branch.marks.push(eager);
                self.branch.slots.len() - 1
            }
        };
        self.branch.live += 1;
        Ok(self.id(node))
    }

    /// Refuses removals of nodes this graph does not have, or of one node
    /// twice.
    pub(super) fn admit_removals(&self, removals: &[NodeId]) -> Result<(), Error> {
        let mut seen = BTreeSet::new();
        for node in removals {
            self.check(*node)?;
            if !seen.insert(*node) {
                return Err(Error::UnknownNode { node: *node });
            }
        }
        Ok(())
    }

    /// Removes the admitted `node`: every node that read it forgets its
    /// reads and recomputes when next settled, seeded into `seeds`; it
    /// forgets its own reads and waits, its obligation ends, and its slot
    /// is vacated under the next generation.
    pub(crate) fn remove(&mut self, node: usize, seeds: &mut Vec<usize>) {
        let readers = self.branch.dependents.take(node);
        for reader in readers.iter() {
            self.forget_reads(*reader);
            seeds.push(*reader);
        }
        self.forget_reads(node);
        self.unregister_produces(node);
        self.release_removed(node);
        if !self.branch.obligations.is_empty() {
            Arc::make_mut(&mut self.branch.obligations).unregister(node);
        }
        self.retime(node, None);
        self.branch.marks.set(node, false);
        self.branch.eager_marked.remove(&node);
        self.branch.subscribed.set(node, false);
        // The admitted node is live: its slot and kind exist.
        let revision = self.branch.revision;
        if let Some(hot) = self.branch.hot.get_mut(node) {
            *hot = Hot::new(revision);
        }
        if let Some(slot) = self.branch.slots.get_mut(node) {
            let generation = slot.generation;
            let mut vacated = Slot::new(None, false);
            vacated.generation = generation.saturating_add(1);
            vacated.vacated = true;
            *slot = vacated;
            // A slot out of generations is retired, never reused.
            if generation.saturating_add(1) < u32::MAX {
                self.branch.free.insert(node);
            }
        }
        if let Some(kind) = Arc::make_mut(&mut self.schema).kinds.get_mut(node) {
            *kind = Kind::Removed;
        }
        self.branch.live -= 1;
    }

    /// Unlinks every read `node` recorded and makes its next evaluation
    /// recompute, whatever it read.
    fn forget_reads(&mut self, node: usize) {
        self.track_demand(node);
        self.stage_relink(node, Vec::new());
        self.flush_readers();
        // Only live nodes forget their reads, so the slot is always found.
        if let Some(slot) = self.branch.slots.get_mut(node) {
            slot.evaluated = false;
            slot.held = false;
        }
    }
}
