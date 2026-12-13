//! A persisted target includes the output, change stamps and exact reads.
//! Admission checks these against the head before settlement can use them.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use worth_id::Stamp;
use worth_signal::{EvaluationMode, NodeId, SettledNode, SettledParts, SettledRead, SettledShape};

use super::state::{DerivedState, Target};
use crate::rows::{RowKey, RowSpace};
use crate::schema::{Produced, Schema};
use crate::Error;

/// Every target of a head and the settled state of those that had one.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct DerivedParts {
    pub(super) revision: Stamp,
    pub(super) nodes: Vec<(Target, Option<Settled>)>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Settled {
    pub(super) value: Produced,
    pub(super) changed: Stamp,
    pub(super) tolerant: Stamp,
    pub(super) anchor: Option<Produced>,
    pub(super) reads: Vec<Read>,
}

/// A materialized target whose inputs could not be checked on reopen.
/// Only the settled part is persisted. A later reopen retries the read.
#[derive(Clone)]
pub(super) struct Deferred {
    pub(super) output: Option<RowKey>,
    pub(super) settled: Settled,
    pub(super) fault: worth_store::Error,
}

/// One read a settled node made. A row read names the logical row it
/// returned and its stamp then, `None` if absent; a read of another output
/// names that output's target and row, and the change stamp it saw; a
/// range read names the aspect it scanned, if it scanned one.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum Read {
    Row {
        key: RowKey,
        seen: Option<Stamp>,
    },
    Output {
        target: Target,
        row: RowKey,
        seen: Stamp,
        tolerant: bool,
    },
    Range {
        low: RowKey,
        high: RowKey,
        part: Option<RowKey>,
        count: u64,
        newest: Option<Stamp>,
    },
}

impl DerivedState {
    /// The settled state of each of `nodes` the graph can export, judged
    /// by walking up only their own node reads: what a checkpoint that
    /// rewrites `k` dirty targets pays, whatever the graph's size.
    pub(super) fn settled_of(
        &self,
        nodes: impl Iterator<Item = NodeId>,
    ) -> BTreeMap<NodeId, Settled> {
        self.by_node(self.graph.export_settled_nodes(nodes))
    }

    /// Every target, with the settled state of each the graph can export.
    pub(super) fn export(&self) -> DerivedParts {
        let mut settled = self.by_node(self.graph.export_settled());
        let mut nodes: Vec<_> = self
            .all_targets()
            .into_iter()
            .map(|(target, node)| (target, settled.remove(&node)))
            .collect();
        nodes.extend(
            self.deferred
                .iter()
                .map(|(target, held)| (*target, Some(held.settled.clone()))),
        );
        if !self.deferred.is_empty() {
            nodes.sort_unstable_by_key(|(target, _)| *target);
        }
        DerivedParts {
            revision: self.revision(),
            nodes,
        }
    }

    /// Full admission for a view checking disclosure against the head:
    /// every target declared, the settled ones hydrated, each read checked
    /// once, by the graph's admission. Only when a read's page cannot be
    /// loaded is each settled target checked alone, and one whose reads
    /// cannot all be loaded deferred undeclared: its output still stands,
    /// and the view can report its fault only if disclosed.
    pub(crate) fn hydrated(
        schema: &Schema,
        rows: &RowSpace,
        parts: &DerivedParts,
    ) -> Result<Self, Error> {
        match Self::hydrate(schema, rows, parts, BTreeMap::new()) {
            Err(Error::Store(_)) => {
                let faults = input_faults(rows, parts)?;
                Self::hydrate(schema, rows, parts, faults)
            }
            hydrated => hydrated,
        }
    }

    pub(super) fn hydrate(
        schema: &Schema,
        rows: &RowSpace,
        parts: &DerivedParts,
        mut faults: BTreeMap<Target, worth_store::Error>,
    ) -> Result<Self, Error> {
        let mut state = Self::fresh(rows)?;
        // Every evaluator must see the full set of unavailable outputs,
        // including targets sorted after it and first read on a later edit.
        if !faults.is_empty() {
            let deferred = Arc::make_mut(&mut state.deferred);
            for (target, part) in &parts.nodes {
                if let (Some(fault), Some(settled)) = (faults.remove(target), part) {
                    let output = match super::subset::output(schema, rows, *target) {
                        Ok(key) => Some(key),
                        Err(Error::Store(_)) => None,
                        Err(err) => return Err(err),
                    };
                    let settled = settled.clone();
                    deferred.insert(
                        *target,
                        Deferred {
                            output,
                            settled,
                            fault,
                        },
                    );
                }
            }
        }
        let mut kept = Vec::with_capacity(parts.nodes.len());
        for (target, settled) in &parts.nodes {
            match settled {
                Some(settled) => {
                    if state.deferred.contains_key(target) {
                        continue;
                    }
                    let node = state.declare(schema, rows, *target)?;
                    kept.push((*target, node, settled));
                }
                None => {
                    state.declare(schema, rows, *target)?;
                }
            }
        }
        let fallen = fallen_readers(&kept);
        if !fallen.is_empty() && state.deferred.is_empty() {
            return Err(Error::Corrupt("missing upstream derived target"));
        }
        let mut nodes = Vec::with_capacity(kept.len());
        for (target, node, settled) in kept {
            if !fallen.contains(&target) {
                for read in &settled.reads {
                    if let Read::Output { target, row, .. } = read
                        && state.node_of(*target).and_then(|id| state.output_of(id)) != Some(*row)
                    {
                        return Err(Error::Corrupt("derived edge key"));
                    }
                }
                nodes.extend(state.settled_parts(node, settled));
            }
        }
        let settled = SettledParts {
            revision: parts.revision,
            nodes,
        };
        if parts.revision < state.revision() {
            return Err(Error::Corrupt("stale derived revision"));
        }
        match state.graph.hydrate_settled_subset(settled) {
            Ok(()) => {}
            Err(worth_signal::Error::SourceRead(store)) => return Err(store),
            Err(_) => return Err(Error::Corrupt("derived target stamps or edges")),
        }
        state.changed_targets.clear();
        Ok(state)
    }

    /// A reader waking before its inputs must retry their producers in
    /// the same graph. Otherwise an unavailable output looks undeclared.
    pub(super) fn take_with_inputs(&mut self, mut pending: Vec<Target>) -> BTreeSet<Target> {
        let mut reached = BTreeSet::new();
        if pending.is_empty() {
            return reached;
        }
        let deferred = Arc::make_mut(&mut self.deferred);
        while let Some(target) = pending.pop() {
            if let Some(held) = deferred.remove(&target) {
                reached.insert(target);
                pending.extend(held.settled.inputs());
            }
        }
        reached
    }

    fn by_node(&self, parts: SettledParts<RowKey, Produced>) -> BTreeMap<NodeId, Settled> {
        parts
            .nodes
            .into_iter()
            .filter_map(|node| Some((node.node, self.of_settled(node)?)))
            .collect()
    }

    /// A node's settled state, if every read is one this crate records: an
    /// output it read is kept by that output's target.
    fn of_settled(&self, node: SettledNode<RowKey, Produced>) -> Option<Settled> {
        let reads = node
            .reads
            .iter()
            .map(|read| match read {
                SettledRead::Row { key, seen, .. } => Some(Read::Row {
                    key: *key,
                    seen: *seen,
                }),
                SettledRead::Range {
                    low,
                    high,
                    part,
                    count,
                    newest,
                    ..
                } => Some(Read::Range {
                    low: *low,
                    high: *high,
                    part: *part,
                    count: *count,
                    newest: *newest,
                }),
                SettledRead::Node {
                    node,
                    seen,
                    tolerant,
                } => Some(Read::Output {
                    target: self.target_of(*node)?,
                    row: self.output_of(*node)?,
                    seen: *seen,
                    tolerant: *tolerant,
                }),
            })
            .collect::<Option<Vec<_>>>()?;
        Some(Settled {
            value: node.value?,
            changed: node.changed,
            tolerant: node.changed_beyond_tolerance,
            anchor: node.anchor,
            reads,
        })
    }

    /// `settled` as the parts of `node`, each output it read named by the
    /// node now computing it; `None` if one has none.
    pub(super) fn settled_parts(
        &self,
        node: NodeId,
        settled: &Settled,
    ) -> Option<SettledNode<RowKey, Produced>> {
        let source = self.source;
        let reads = settled
            .reads
            .iter()
            .map(|read| match *read {
                Read::Row { key, seen } => Some(SettledRead::Row { source, key, seen }),
                Read::Range {
                    low,
                    high,
                    part,
                    count,
                    newest,
                } => Some(SettledRead::Range {
                    source,
                    low,
                    high,
                    part,
                    count,
                    newest,
                }),
                Read::Output {
                    target,
                    seen,
                    tolerant,
                    ..
                } => Some(SettledRead::Node {
                    node: self.node_of(target)?,
                    seen,
                    tolerant,
                }),
            })
            .collect::<Option<Vec<_>>>()?;
        Some(SettledNode {
            node,
            shape: SettledShape::Derived {
                mode: EvaluationMode::Fresh,
            },
            value: Some(settled.value.clone()),
            changed: settled.changed,
            changed_beyond_tolerance: settled.tolerant,
            anchor: settled.anchor.clone(),
            reads,
        })
    }
}

impl Settled {
    pub(super) fn inputs(&self) -> impl Iterator<Item = Target> + '_ {
        self.reads.iter().filter_map(|read| match read {
            Read::Output { target, .. } => Some(*target),
            Read::Row { .. } | Read::Range { .. } => None,
        })
    }
}

/// Only the fault retry builds this reverse map. Propagate the original
/// store error through every output edge before declaring any producer.
fn input_faults(
    rows: &RowSpace,
    parts: &DerivedParts,
) -> Result<BTreeMap<Target, worth_store::Error>, Error> {
    let mut faults = BTreeMap::new();
    let mut readers: BTreeMap<Target, Vec<Target>> = BTreeMap::new();
    for (target, part) in &parts.nodes {
        let Some(settled) = part else { continue };
        match load_reads(rows, settled) {
            Ok(()) => {}
            Err(Error::Store(fault)) => {
                faults.insert(*target, fault);
            }
            Err(error) => return Err(error),
        }
        for input in settled.inputs() {
            readers.entry(input).or_default().push(*target);
        }
    }
    let mut pending: Vec<_> = faults
        .iter()
        .map(|(&key, fault)| (key, fault.clone()))
        .collect();
    while let Some((target, fault)) = pending.pop() {
        for reader in readers.remove(&target).unwrap_or_default() {
            if let std::collections::btree_map::Entry::Vacant(slot) = faults.entry(reader) {
                slot.insert(fault.clone());
                pending.push((reader, fault.clone()));
            }
        }
    }
    Ok(faults)
}

/// A settled target stands only on outputs that stand too. Both the
/// parts tree and rewind supply targets in sorted order. Use that order
/// for upstream lookups instead of rebuilding a map of every target.
fn fallen_readers(kept: &[(Target, NodeId, &Settled)]) -> BTreeSet<Target> {
    let mut readers: BTreeMap<Target, Vec<Target>> = BTreeMap::new();
    let mut pending = Vec::new();
    for (target, _, settled) in kept {
        for input in settled.inputs() {
            if kept.binary_search_by_key(&input, |entry| entry.0).is_ok() {
                readers.entry(input).or_default().push(*target);
            } else {
                pending.push(*target);
            }
        }
    }
    let mut fallen = BTreeSet::new();
    while let Some(target) = pending.pop() {
        if fallen.insert(target) {
            pending.extend(readers.remove(&target).unwrap_or_default());
        }
    }
    fallen
}

/// Check each retained input, preserving the page fault for inspection.
fn load_reads(rows: &RowSpace, settled: &Settled) -> Result<(), Error> {
    for read in &settled.reads {
        match read {
            Read::Row { key, .. } => rows.get(key).map(drop)?,
            Read::Range { low, high, .. } => rows.range_stamp(&(*low..=*high)).map(drop)?,
            Read::Output { .. } => {}
        }
    }
    Ok(())
}
