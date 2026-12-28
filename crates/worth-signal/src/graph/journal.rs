//! Undoing a refused settlement. While a settlement runs, each node is
//! journaled as it stood just before the settlement first changes it; a
//! refusal then puts every journaled node back, newest first, so the graph
//! is exactly as it was before the call: no node keeps an output, read or
//! mark derived from a snapshot that could not be read in full. Only work
//! running out keeps what was settled, every settled node consistent.
//!
//! Journaling copies nothing that settling would not drop anyway: a node's
//! flags are copied when it is first touched, and its output, anchor and
//! reads are moved into the journal as settling replaces them.

use std::sync::Arc;
use worth_ptree::RegionLaw;

use super::recorded::Recorded;
use super::regions::Crossings;
use crate::graph::bounds::{GraphKey, GraphRow, GraphStore, GraphValue};
use crate::graph::branch::Scratch;
use crate::graph::hot::Hot;
use crate::graph::obligation::ObligationTable;
use crate::graph::Graph;
use crate::time::{TemporalState, Tick};
use crate::{Error, StoreFault};

/// One node as it stood before a settlement first changed it. The output,
/// anchor and reads are kept once replaced; `None` means not replaced.
pub(crate) struct Undo<K, V, G: RegionLaw> {
    node: usize,
    hot: Option<Hot>,
    evaluated: bool,
    held: bool,
    recompute: bool,
    crossings: Crossings<G>,
    timing: TemporalState,
    wake: Option<Tick>,
    marked: bool,
    value: Option<Option<V>>,
    anchor: Option<Option<V>>,
    prior: Option<Arc<V>>,
    deps: Option<Recorded<K, G>>,
}

/// What a refused settlement restores besides its journaled nodes: the
/// obligations, and the frontier as it stood, since a settlement only
/// appends to it.
pub(crate) struct Savepoint<V> {
    obligations: Arc<ObligationTable<V>>,
    frontier: usize,
}

impl<K, V, G: RegionLaw> Scratch<K, V, G> {
    fn entry(&mut self, node: usize) -> Option<&mut Undo<K, V, G>> {
        self.undo.iter_mut().rev().find(|undo| undo.node == node)
    }

    /// Keeps `old`, the output a settlement replaced, unless one was kept.
    pub(crate) fn keep_value(&mut self, node: usize, old: Option<V>) {
        if let Some(undo) = self.entry(node) {
            undo.value.get_or_insert(old);
        }
    }

    pub(super) fn keep_anchor(&mut self, node: usize, old: Option<V>) {
        if let Some(undo) = self.entry(node) {
            undo.anchor.get_or_insert(old);
        }
    }

    pub(super) fn keep_deps(&mut self, node: usize, old: Recorded<K, G>) {
        if let Some(undo) = self.entry(node) {
            undo.deps.get_or_insert(old);
        }
    }
}

impl<K: GraphKey, V: GraphValue, R: GraphRow, N: GraphStore<K, R>, G: RegionLaw>
    Graph<K, V, R, N, G>
{
    /// Starts journaling a settlement.
    pub(crate) fn savepoint(&mut self) -> Savepoint<V> {
        // A settlement can change values without advancing the revision.
        self.branch.scratch.wave_snapshot.take();
        self.branch.scratch.journaling = true;
        Savepoint {
            obligations: Arc::clone(&self.branch.obligations),
            frontier: self.branch.frontier.len(),
        }
    }

    /// Journals `node` as it stands, before the settlement changes it.
    /// Only live nodes are settled, so the slot is always found.
    pub(crate) fn touch(&mut self, node: usize) {
        if !self.branch.scratch.journaling {
            return;
        }
        let Some(slot) = self.branch.slots.get(node) else {
            return;
        };
        let undo = Undo {
            node,
            hot: self.branch.hot.get(node).copied(),
            evaluated: slot.evaluated,
            held: slot.held,
            recompute: slot.recompute,
            crossings: slot.crossings.clone(),
            timing: slot.timing(),
            wake: slot.wake(),
            marked: self.branch.marks[node],
            value: None,
            anchor: None,
            prior: slot.prior().cloned(),
            deps: None,
        };
        self.branch.scratch.undo.push(undo);
    }

    /// Ends the settlement journaled since `savepoint`: a refusal undoes all
    /// of it; success, or work cancelled or exhausted, keeps what it settled.
    pub(crate) fn conclude<T>(
        &mut self,
        savepoint: Savepoint<V>,
        result: Result<T, StoreFault<N::Error>>,
    ) -> Result<T, StoreFault<N::Error>> {
        self.branch.scratch.journaling = false;
        let mut undo = std::mem::take(&mut self.branch.scratch.undo);
        if matches!(
            &result,
            Err(error) if !matches!(error, StoreFault::Domain(Error::Work(_)))
        ) {
            while let Some(entry) = undo.pop() {
                self.restore(entry);
            }
            self.branch.obligations = savepoint.obligations;
            self.branch.frontier.truncate(savepoint.frontier);
            self.branch.scratch.readers.clear();
        } else {
            self.flush_readers();
        }
        undo.clear();
        self.branch.scratch.undo = undo;
        result
    }

    /// Puts back what `undo` journaled. A journaled node was touched while
    /// live, so each slot lookup finds it.
    fn restore(&mut self, undo: Undo<K, V, G>) {
        let node = undo.node;
        if let Some(prior) = undo.deps {
            let current = self
                .branch
                .slots
                .get(node)
                .map(|slot| Arc::clone(&slot.deps.targets))
                .unwrap_or_default();
            if !super::edges::same_shape(&current, &prior.targets) {
                self.move_dependents(node, &current, &prior.targets);
            }
            if let Some(slot) = self.branch.slots.get_mut(node) {
                slot.deps = prior;
            }
        }
        self.retime(node, undo.wake);
        if let (Some(hot), Some(prior)) = (self.branch.hot.get_mut(node), undo.hot) {
            *hot = prior;
        }
        if let Some(slot) = self.branch.slots.get_mut(node) {
            slot.evaluated = undo.evaluated;
            slot.held = undo.held;
            slot.recompute = undo.recompute;
            slot.crossings = undo.crossings;
            if slot.timing() != undo.timing {
                slot.gates().timing = undo.timing;
            }
            if let Some(value) = undo.value {
                slot.value = value;
            }
            if undo.prior.is_some() || slot.prior().is_some() {
                slot.gates().prior = undo.prior;
            }
            if let Some(anchor) = undo.anchor {
                slot.gates().anchor = anchor;
            }
        }
        self.branch.marks.set(node, undo.marked);
        if undo.marked && self.schema.is_eager(node) {
            self.branch.eager_marked.insert(node);
        }
    }
}
