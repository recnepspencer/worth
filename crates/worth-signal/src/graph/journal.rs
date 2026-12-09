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

use worth_ptree::{CountAndMaxStamp, NodeStore, Stamped};

use crate::graph::branch::Scratch;
use crate::graph::dependency::Dep;
use crate::graph::memo::TierTwoCache;
use crate::graph::obligation::ObligationTable;
use crate::graph::slot::ChangeStamps;
use crate::graph::Graph;
use crate::time::{TemporalState, Tick};
use crate::Error;

/// One node as it stood before a settlement first changed it. The output,
/// anchor and reads are kept once replaced; `None` means not replaced.
pub(crate) struct Undo<K, V> {
    node: usize,
    stamps: ChangeStamps,
    evaluated: bool,
    held: bool,
    timing: TemporalState,
    wake: Option<Tick>,
    marked: bool,
    value: Option<Option<V>>,
    anchor: Option<Option<V>>,
    deps: Option<Prior<K>>,
}

/// Replaced reads: moved out of a slot that owned them, or the list a fork
/// still shares.
pub(crate) enum Prior<K> {
    Owned(Vec<Dep<K>>),
    Shared(Arc<Vec<Dep<K>>>),
}

/// What a refused settlement restores besides its journaled nodes.
pub(crate) struct Savepoint<K, V, R> {
    obligations: Arc<ObligationTable<V>>,
    cache: Option<TierTwoCache<K, V, R>>,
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

    pub(crate) fn keep_anchor(&mut self, node: usize, old: Option<V>) {
        if let Some(undo) = self.entry(node) {
            undo.anchor.get_or_insert(old);
        }
    }

    pub(crate) fn keep_deps(&mut self, node: usize, old: Prior<K>) {
        if let Some(undo) = self.entry(node) {
            undo.deps.get_or_insert(old);
        }
    }
}

impl<K, V, R, N> Graph<K, V, R, N>
where
    K: Ord + Clone + Send + Sync,
    V: Clone + PartialEq + Send + Sync,
    R: Stamped + Clone + PartialEq + Send + Sync,
    N: NodeStore<K, R, CountAndMaxStamp, Handle: Send + Sync, Error: Send> + Clone + Send + Sync,
{
    /// Starts journaling a settlement.
    pub(crate) fn savepoint(&mut self) -> Savepoint<K, V, R> {
        self.branch.scratch.journaling = true;
        Savepoint {
            obligations: Arc::clone(&self.branch.obligations),
            cache: self.branch.cache.clone(),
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
            stamps: slot.stamps,
            evaluated: slot.evaluated,
            held: slot.held,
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
        savepoint: Savepoint<K, V, R>,
        result: Result<T, Error<N::Error>>,
    ) -> Result<T, Error<N::Error>> {
        self.branch.scratch.journaling = false;
        let mut undo = std::mem::take(&mut self.branch.scratch.undo);
        if matches!(&result, Err(error) if !matches!(error, Error::Work(_))) {
            while let Some(entry) = undo.pop() {
                self.restore(entry);
            }
            self.branch.obligations = savepoint.obligations;
            self.branch.cache = savepoint.cache;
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
        if let Some(slot) = self.branch.slots.get_mut(node) {
            slot.stamps = undo.stamps;
            slot.evaluated = undo.evaluated;
            slot.held = undo.held;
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
