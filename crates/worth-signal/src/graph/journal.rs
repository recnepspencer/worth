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

use crate::graph::bounds::{GraphKey, GraphRow, GraphStore, GraphValue};
use crate::graph::branch::Scratch;
use crate::graph::dependency::Dep;
use crate::graph::hot::Hot;
use crate::graph::obligation::ObligationTable;
use crate::graph::Graph;
use crate::time::{TemporalState, Tick};
use crate::Error;

/// One node as it stood before a settlement first changed it. The output,
/// anchor and reads are kept once replaced; `None` means not replaced.
pub(crate) struct Undo<K, V> {
    node: usize,
    hot: Option<Hot>,
    evaluated: bool,
    held: bool,
    recompute: bool,
    timing: TemporalState,
    wake: Option<Tick>,
    marked: bool,
    value: Option<Option<V>>,
    anchor: Option<Option<V>>,
    deps: Option<Prior<K>>,
}

/// Replaced reads: moved out of a slot that owned them, or the list a fork
/// still shares.
pub(super) enum Prior<K> {
    Owned(Vec<Dep<K>>),
    Shared(Arc<Vec<Dep<K>>>),
}

/// What a refused settlement restores besides its journaled nodes: the
/// obligations, and the frontier as it stood, since a settlement only
/// appends to it.
pub(crate) struct Savepoint<V> {
    obligations: Arc<ObligationTable<V>>,
    frontier: usize,
}

impl<K, V> Scratch<K, V> {
    fn entry(&mut self, node: usize) -> Option<&mut Undo<K, V>> {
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

    pub(super) fn keep_deps(&mut self, node: usize, old: Prior<K>) {
        if let Some(undo) = self.entry(node) {
            undo.deps.get_or_insert(old);
        }
    }
}

impl<K: GraphKey, V: GraphValue, R: GraphRow, N: GraphStore<K, R>> Graph<K, V, R, N> {
    /// Starts journaling a settlement.
    pub(crate) fn savepoint(&mut self) -> Savepoint<V> {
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
            timing: slot.timing,
            wake: slot.wake,
            marked: self.branch.marks[node],
            value: None,
            anchor: None,
            deps: None,
        };
        self.branch.scratch.undo.push(undo);
    }

    /// Ends the settlement journaled since `savepoint`: a refusal undoes all
    /// of it; success, or work cancelled or exhausted, keeps what it settled.
    pub(crate) fn conclude<T>(
        &mut self,
        savepoint: Savepoint<V>,
        result: Result<T, Error<N::Error>>,
    ) -> Result<T, Error<N::Error>> {
        self.branch.scratch.journaling = false;
        let mut undo = std::mem::take(&mut self.branch.scratch.undo);
        if matches!(&result, Err(error) if !matches!(error, Error::Work(_))) {
            while let Some(entry) = undo.pop() {
                self.restore(entry);
            }
            self.branch.obligations = savepoint.obligations;
            self.branch.frontier.truncate(savepoint.frontier);
        }
        undo.clear();
        self.branch.scratch.undo = undo;
        result
    }

    /// Puts back what `undo` journaled. A journaled node was touched while
    /// live, so each slot lookup finds it.
    fn restore(&mut self, undo: Undo<K, V>) {
        let node = undo.node;
        if let Some(prior) = undo.deps {
            let current = self
                .branch
                .slots
                .get(node)
                .map(|slot| Arc::clone(&slot.deps))
                .unwrap_or_default();
            let prior = match prior {
                Prior::Owned(deps) => Arc::new(deps),
                Prior::Shared(deps) => deps,
            };
            self.reindex(node, &current, &prior);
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
            slot.timing = undo.timing;
            if let Some(value) = undo.value {
                slot.value = value;
            }
            if let Some(anchor) = undo.anchor {
                slot.anchor = anchor;
            }
        }
        self.branch.marks.set(node, undo.marked);
        if undo.marked && self.schema.is_eager(node) {
            self.branch.eager_marked.insert(node);
        }
    }
}
