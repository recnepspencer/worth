//! A branch head's derived state as plain data: every target, and for each
//! settled one its output, change stamps and exactly what it last read.
//! Hydrating declares the targets afresh and hands the settled ones to
//! `worth-signal`, whose admission checks each read against the rows once,
//! so a healthy head comes back with no producer run; parts the rows
//! contradict are refused by the graph and its nodes simply settle again.

use std::collections::{BTreeMap, BTreeSet};

use worth_id::Stamp;
use worth_signal::{EvaluationMode, NodeId};
use worth_signal::{SettledNode, SettledParts, SettledRead, SettledShape};

use super::parts::{Dirty, PartsTree};
use super::state::{DerivedState, Target};
use crate::rows::{RowKey, RowSpace};
use crate::schema::{Produced, Schema};
use crate::Error;

/// Every target of a head and the settled state of those that had one.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct DerivedParts {
    pub(super) revision: Stamp,
    pub(super) nodes: Vec<(Target, Option<Settled>)>,
}

#[derive(Clone, Debug, PartialEq)]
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
    pub(super) settled: Settled,
    pub(super) fault: worth_store::Error,
}

/// One read a settled node made. A row read names the logical row it
/// returned and its stamp then, `None` if absent; a read of another output
/// names that output's target and row, and the change stamp it saw; a
/// range read names the aspect it scanned, if it scanned one.
#[derive(Clone, Debug, PartialEq)]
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

/// The parts tree a hydrated head stands on and the targets that differ
/// from it, kept only when the graph admits every hydrated part.
pub(super) type Base = Option<(PartsTree, Dirty)>;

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

    /// The head over `rows` that `parts` describe, standing on `base`:
    /// every target declared, the settled ones hydrated, each read checked
    /// once, by the graph's admission. Only when a read's page cannot be
    /// loaded is each settled target checked alone, and one whose reads
    /// cannot all be loaded deferred undeclared: its output still stands,
    /// and it settles again once a commit touches what it read. Parts the
    /// graph refuses leave every node to settle again, on no base.
    pub(crate) fn hydrated(
        schema: &Schema,
        rows: &RowSpace,
        parts: &DerivedParts,
        base: Base,
    ) -> Result<Self, Error> {
        match Self::hydrate(schema, rows, parts, base.clone(), |_| Ok(())) {
            Err(Error::Store(_)) => Self::hydrate(schema, rows, parts, base, |settled| {
                load_reads(rows, settled)
            }),
            hydrated => hydrated,
        }
    }

    fn hydrate(
        schema: &Schema,
        rows: &RowSpace,
        parts: &DerivedParts,
        base: Base,
        check: impl Fn(&Settled) -> Result<(), Error>,
    ) -> Result<Self, Error> {
        let mut state = Self::fresh(rows)?;
        let mut kept = Vec::with_capacity(parts.nodes.len());
        let mut unsettled = Vec::new();
        for (target, settled) in &parts.nodes {
            match settled {
                Some(settled) => {
                    match check(settled) {
                        Ok(()) => {}
                        Err(Error::Store(fault)) => {
                            state.defer(
                                *target,
                                Deferred {
                                    settled: settled.clone(),
                                    fault,
                                },
                            );
                            continue;
                        }
                        Err(error) => return Err(error),
                    }
                    let node = state.declare(schema, rows, *target)?;
                    kept.push((*target, node, settled));
                }
                None => {
                    state.declare(schema, rows, *target)?;
                    unsettled.push(*target);
                }
            }
        }
        let fallen = fallen_readers(&kept);
        let mut nodes = Vec::with_capacity(kept.len());
        for (target, node, settled) in kept {
            if fallen.contains(&target) {
                unsettled.push(target);
            } else {
                nodes.extend(state.settled_parts(node, settled));
            }
        }
        let settled = SettledParts {
            revision: parts.revision,
            nodes,
        };
        let admitted = parts.revision >= state.revision()
            && match state.graph.hydrate_settled(settled) {
                Ok(()) => true,
                Err(worth_signal::Error::SourceRead(store)) => return Err(store),
                Err(_refused_parts_settle_again) => false,
            };
        state.stand_on(admitted.then_some(base).flatten(), unsettled);
        Ok(state)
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
    fn settled_parts(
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

/// A settled target stands only on outputs that stand too. Both the
/// parts tree and rewind supply targets in sorted order. Use that order
/// for upstream lookups instead of rebuilding a map of every target.
fn fallen_readers(kept: &[(Target, NodeId, &Settled)]) -> BTreeSet<Target> {
    let mut readers: BTreeMap<Target, Vec<Target>> = BTreeMap::new();
    let mut pending = Vec::new();
    for (target, _, settled) in kept {
        for read in &settled.reads {
            if let Read::Output {
                target: upstream, ..
            } = read
            {
                if kept.binary_search_by_key(upstream, |entry| entry.0).is_ok() {
                    readers.entry(*upstream).or_default().push(*target);
                } else {
                    pending.push(*target);
                }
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
