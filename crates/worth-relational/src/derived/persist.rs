//! A persisted target includes the output, change stamps and exact reads.
//! Admission checks these against the head before settlement can use them.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use worth_id::Stamp;
use worth_signal::{EvaluationMode, NodeId, SettledNode, SettledParts, SettledShape};
use worth_value::InlineBytes;

use super::state::{DerivedState, Target};
use crate::regions::{RowRegion, RowRegions};
use crate::rows::{RowKey, RowSpace};
use crate::schema::{Produced, Schema};
use crate::Error;

/// Every target of a head and the settled state of those that had one.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct DerivedParts {
    pub(super) revision: Stamp,
    pub(super) nodes: Vec<(Target, Option<Settled>)>,
    /// Unsettled child specs carried across in-memory graph extensions.
    pub(super) child_specs: BTreeMap<Target, (InlineBytes, InlineBytes)>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Settled(pub(super) Arc<Settlement>);

impl std::ops::Deref for Settled {
    type Target = Settlement;
    fn deref(&self) -> &Settlement {
        &self.0
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Settlement {
    pub(super) value: Produced,
    pub(super) changed: Stamp,
    pub(super) tolerant: Stamp,
    pub(super) anchor: Option<Produced>,
    pub(super) reads: Vec<Read>,
    /// Dynamic child `(key, payload)` for keyed child targets; `None` for roots.
    pub(super) child: Option<(InlineBytes, InlineBytes)>,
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
/// range read names the aspect it scanned, if it scanned one; a region read
/// names what an index probe asked for, found or not.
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
    Region {
        region: Arc<RowRegion>,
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
        let mut child_specs = BTreeMap::new();
        let mut nodes: Vec<_> = self
            .all_targets()
            .into_iter()
            .map(|(target, node)| {
                let part = settled.remove(&node);
                if part.is_none()
                    && target.is_child()
                    && let Some(spec) = self.child_spec(node)
                {
                    child_specs.insert(target, spec);
                }
                (target, part)
            })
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
            child_specs,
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
        let mut state = Self::fresh(schema, rows)?;
        // Every evaluator must see the full set of unavailable outputs,
        // including targets sorted after it and first read on a later edit.
        if !faults.is_empty() {
            let deferred = Arc::make_mut(&mut state.deferred);
            for (target, part) in &parts.nodes {
                if let (Some(fault), Some(settled)) = (faults.remove(target), part) {
                    let output = match super::advance::output(schema, rows, *target) {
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
        let settled = state.declare_parts(schema, rows, parts, false)?;
        if parts.revision < state.revision() {
            return Err(Error::Corrupt("stale derived revision"));
        }
        admitted(state.graph.hydrate_settled_subset(settled))?;
        state.changed_targets = Default::default();
        Ok(state)
    }

    /// Adds settled `parts` of the head this graph was opened from. Every
    /// node already here keeps its record, so one a commit only marked is
    /// still verified before it runs.
    pub(super) fn extend(
        &mut self,
        schema: &Schema,
        rows: &RowSpace,
        parts: &DerivedParts,
    ) -> Result<(), Error> {
        let changed = self.changed_targets.clone();
        let settled = self.declare_parts(schema, rows, parts, true)?;
        admitted(self.graph.extend_settled(settled))?;
        self.changed_targets = changed;
        Ok(())
    }

    /// Declares every target of `parts` that is not deferred and answers
    /// the settled state of those whose inputs stand too: among the parts,
    /// or when `extending`, already in the graph, which checks them.
    fn declare_parts(
        &mut self,
        schema: &Schema,
        rows: &RowSpace,
        parts: &DerivedParts,
        extending: bool,
    ) -> Result<SettledParts<RowKey, Produced, RowRegions>, Error> {
        let mut kept = Vec::with_capacity(parts.nodes.len());
        for (target, settled) in &parts.nodes {
            if settled.is_some() && self.deferred.contains_key(target) {
                continue;
            }
            let child = match settled {
                Some(settled) => settled.child.clone(),
                None => parts.child_specs.get(target).cloned(),
            };
            let node = self.declare(schema, rows, *target, child)?;
            kept.extend(settled.as_ref().map(|settled| (*target, node, settled)));
        }
        let fallen = fallen_readers(&kept, |input| extending && self.node_of(input).is_some());
        if !fallen.is_empty() && self.deferred.is_empty() {
            return Err(Error::Corrupt("missing upstream derived target"));
        }
        let mut nodes = Vec::with_capacity(kept.len());
        for (target, node, settled) in kept {
            if !fallen.contains(&target) {
                for read in &settled.reads {
                    if let Read::Output { target, row, .. } = read
                        && self.node_of(*target).and_then(|id| self.output_of(id)) != Some(*row)
                    {
                        return Err(Error::Corrupt("derived edge key"));
                    }
                }
                nodes.extend(self.settled_parts(node, settled));
            }
        }
        Ok(SettledParts {
            revision: parts.revision,
            nodes,
        })
    }

    fn by_node(
        &self,
        parts: SettledParts<RowKey, Produced, RowRegions>,
    ) -> BTreeMap<NodeId, Settled> {
        parts
            .nodes
            .into_iter()
            .filter_map(|node| Some((node.node, self.of_settled(node)?)))
            .collect()
    }

    /// A node's settled state, if every read is one this crate records: an
    /// output it read is kept by that output's target.
    fn of_settled(&self, node: SettledNode<RowKey, Produced, RowRegions>) -> Option<Settled> {
        let reads = node
            .reads
            .iter()
            .map(|read| self.recorded(read))
            .collect::<Option<Vec<_>>>()?;
        Some(Settled(Arc::new(Settlement {
            value: node.value?,
            changed: node.changed,
            tolerant: node.changed_beyond_tolerance,
            anchor: node.anchor,
            reads,
            child: self.child_spec(node.node),
        })))
    }

    /// `settled` as the parts of `node`, each output it read named by the
    /// node now computing it; `None` if one has none.
    pub(super) fn settled_parts(
        &self,
        node: NodeId,
        settled: &Settled,
    ) -> Option<SettledNode<RowKey, Produced, RowRegions>> {
        let reads = settled
            .reads
            .iter()
            .map(|read| self.reading(read))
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
            Read::Row { .. } | Read::Range { .. } | Read::Region { .. } => None,
        })
    }
}

fn admitted(result: Result<(), worth_signal::StoreFault<Error>>) -> Result<(), Error> {
    result.map_err(|fault| match fault {
        worth_signal::StoreFault::Storage(store) => store,
        worth_signal::StoreFault::Domain(_) => Error::Corrupt("derived target stamps or edges"),
    })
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
fn fallen_readers(
    kept: &[(Target, NodeId, &Settled)],
    stands: impl Fn(Target) -> bool,
) -> BTreeSet<Target> {
    let mut readers: BTreeMap<Target, Vec<Target>> = BTreeMap::new();
    let mut pending = Vec::new();
    for (target, _, settled) in kept {
        for input in settled.inputs() {
            if kept.binary_search_by_key(&input, |entry| entry.0).is_ok() {
                readers.entry(input).or_default().push(*target);
            } else if !stands(input) {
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
            // A region holds no page: the graph asks each commit about it.
            Read::Output { .. } | Read::Region { .. } => {}
        }
    }
    Ok(())
}
