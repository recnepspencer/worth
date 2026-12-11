//! A branch head's derived state as plain data: every target, and for each
//! settled one its output, change stamps and exactly what it last read.
//! Hydrating declares the targets afresh and hands the settled ones to
//! `worth-signal`, whose admission checks each read against the rows once,
//! so a healthy head comes back with no producer run; parts the rows
//! contradict are refused by the graph and its nodes simply settle again.

use std::collections::BTreeMap;

use worth_id::Stamp;
use worth_signal::{EvaluationMode, NodeId};
use worth_signal::{SettledNode, SettledParts, SettledRead, SettledShape};

use super::parts::{Dirty, PartsTree};
use super::state::{DerivedState, Target};
use crate::rows::{RowKey, RowSpace};
use crate::schema::{AspectMasks, Produced, Schema};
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

/// One read a settled node made. A row read names the logical row it
/// returned and whether its tree entry (an entity's bundle, for a bundled
/// row) was present.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Read {
    Row {
        key: RowKey,
        present: bool,
    },
    Range {
        low: RowKey,
        high: RowKey,
        count: u64,
        newest: Option<Stamp>,
    },
}

/// The parts tree a hydrated head stands on and the targets that differ
/// from it, kept only when the graph admits every hydrated part.
pub(super) type Base = Option<(PartsTree, Dirty)>;

impl DerivedState {
    /// The settled state of every node the graph can export.
    pub(super) fn settled_by_node(&self) -> BTreeMap<NodeId, Settled> {
        by_node(self.graph.export_settled(), &self.masks)
    }

    /// The settled state of each of `nodes` the graph can export, judged
    /// by walking up only their own node reads: what a checkpoint that
    /// rewrites `k` dirty targets pays, whatever the graph's size.
    pub(super) fn settled_of(&self, nodes: Vec<NodeId>) -> BTreeMap<NodeId, Settled> {
        by_node(self.graph.export_settled_nodes(nodes), &self.masks)
    }

    /// Every target, with the settled state of each the graph can export.
    pub(crate) fn export(&self) -> DerivedParts {
        let settled = self.settled_by_node();
        let mut nodes: Vec<_> = self
            .all_targets()
            .into_iter()
            .map(|(target, node)| (target, settled.get(&node).cloned()))
            .collect();
        nodes.extend(
            self.deferred
                .iter()
                .map(|(target, settled)| (*target, Some(settled.clone()))),
        );
        nodes.sort_unstable_by_key(|(target, _)| *target);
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
        match Self::hydrate(schema, rows, parts, base.clone(), |_| Ok(true)) {
            Err(Error::Store(_)) => {
                Self::hydrate(schema, rows, parts, base, |settled| readable(rows, settled))
            }
            hydrated => hydrated,
        }
    }

    fn hydrate(
        schema: &Schema,
        rows: &RowSpace,
        parts: &DerivedParts,
        base: Base,
        readable: impl Fn(&Settled) -> Result<bool, Error>,
    ) -> Result<Self, Error> {
        let mut state = Self::fresh(schema, rows)?;
        let (mut nodes, mut unsettled) = (Vec::new(), Vec::new());
        for (target, settled) in &parts.nodes {
            match settled {
                Some(settled) if !readable(settled)? => state.defer(*target, settled.clone()),
                Some(settled) => {
                    let node = state.declare(schema, *target)?;
                    nodes.push(into_settled(node, settled, state.source, &state.masks));
                }
                None => {
                    state.declare(schema, *target)?;
                    unsettled.push(*target);
                }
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
}

fn by_node(
    parts: SettledParts<RowKey, Produced>,
    masks: &AspectMasks,
) -> BTreeMap<NodeId, Settled> {
    parts
        .nodes
        .iter()
        .filter_map(|node| Some((node.node, of_settled(node, masks)?)))
        .collect()
}

/// Whether every row and range `settled` read can be loaded from `rows`;
/// an error other than a page that cannot be loaded is the caller's.
fn readable(rows: &RowSpace, settled: &Settled) -> Result<bool, Error> {
    for read in &settled.reads {
        let loaded = match read {
            Read::Row { key, .. } => rows.get(key).map(drop),
            Read::Range { low, high, .. } => rows.range_stamp(&(*low..=*high)).map(drop),
        };
        match loaded {
            Ok(()) => {}
            Err(Error::Store(_)) => return Ok(false),
            Err(error) => return Err(error),
        }
    }
    Ok(true)
}

/// A node's settled state, if every read is one this crate records: a
/// row read is kept by the logical row its key and mask name.
fn of_settled(node: &SettledNode<RowKey, Produced>, masks: &AspectMasks) -> Option<Settled> {
    let reads = node
        .reads
        .iter()
        .map(|read| match read {
            SettledRead::Row {
                key,
                aspects,
                present,
                ..
            } => Some(Read::Row {
                key: masks.logical(key, *aspects)?,
                present: *present,
            }),
            SettledRead::Range {
                low,
                high,
                count,
                newest,
                ..
            } => Some(Read::Range {
                low: *low,
                high: *high,
                count: *count,
                newest: *newest,
            }),
            SettledRead::Node { .. } => None,
        })
        .collect::<Option<Vec<_>>>()?;
    Some(Settled {
        value: node.value.clone()?,
        changed: node.changed,
        tolerant: node.changed_beyond_tolerance,
        anchor: node.anchor.clone(),
        reads,
    })
}

fn into_settled(
    node: NodeId,
    settled: &Settled,
    source: worth_signal::SourceId,
    masks: &AspectMasks,
) -> SettledNode<RowKey, Produced> {
    let reads = settled
        .reads
        .iter()
        .map(|read| match *read {
            Read::Row { key, present } => {
                let (key, aspects) = masks.physical(&key);
                SettledRead::Row {
                    source,
                    key,
                    aspects,
                    present,
                }
            }
            Read::Range {
                low,
                high,
                count,
                newest,
            } => SettledRead::Range {
                source,
                low,
                high,
                count,
                newest,
            },
        })
        .collect();
    SettledNode {
        node,
        shape: SettledShape::Derived {
            mode: EvaluationMode::Fresh,
        },
        value: Some(settled.value.clone()),
        changed: settled.changed,
        changed_beyond_tolerance: settled.tolerant,
        anchor: settled.anchor.clone(),
        reads,
    }
}
