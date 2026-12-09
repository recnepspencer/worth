//! A graph's settled nodes as plain data, so a graph reopened cold starts
//! them clean: their outputs, when those last changed, and exactly what each
//! last read. [`Graph::hydrate_settled`] takes them back.

use std::collections::BTreeSet;

use worth_id::Stamp;
use worth_ptree::{CountAndMaxStamp, NodeStore, Stamped};

use crate::graph::aspect::AspectMask;
use crate::graph::dependency::Dep;
use crate::graph::node::{Condition, EvaluationMode, NodeId};
use crate::graph::source::SourceId;
use crate::graph::Graph;

// v2-guard: plain-data
/// The settled nodes of a graph at `revision`, as plain data, for
/// persistence. Every input is included, and every derived node that was
/// up to date and reads only nodes included.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SettledParts<K, V> {
    /// The revision the nodes are settled at.
    pub revision: Stamp,
    /// In node order.
    pub nodes: Vec<SettledNode<K, V>>,
}

// v2-guard: plain-data
/// One settled node.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SettledNode<K, V> {
    pub node: NodeId,
    pub value: Option<V>,
    /// When the output last changed.
    pub changed: Stamp,
    /// When it last changed beyond the node's tolerance.
    pub changed_beyond_tolerance: Stamp,
    /// The output tolerant readers last saw change.
    pub anchor: Option<V>,
    /// What its last evaluation read, in read order; none for an input.
    pub reads: Vec<SettledRead<K>>,
}

/// One read a settled node's last evaluation made. A row or range read is
/// as of the parts' revision.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SettledRead<K> {
    /// The output of `node`, which last changed at `seen` as the reader
    /// sees it, exactly or within tolerance.
    Node {
        node: NodeId,
        seen: Stamp,
        tolerant: bool,
    },
    /// The `aspects` of the row at `key`, which was `present` or absent.
    Row {
        source: SourceId,
        key: K,
        aspects: AspectMask,
        present: bool,
    },
    /// The rows from `low` to `high`: `count` of them, the newest written
    /// at `newest`.
    Range {
        source: SourceId,
        low: K,
        high: K,
        count: u64,
        newest: Option<Stamp>,
    },
}

impl<K, V, R, N> Graph<K, V, R, N>
where
    K: Ord + Clone + Send + Sync,
    V: Clone + PartialEq + Send + Sync,
    R: Stamped + Clone + PartialEq + Send + Sync,
    N: NodeStore<K, R, CountAndMaxStamp, Handle: Send + Sync, Error: Send> + Clone + Send + Sync,
{
    /// Every input and every up-to-date derived node whose output is a
    /// function of its reads and its history, as plain data. Left out, and
    /// so recomputed after a reopen: async nodes (their obligations export
    /// through [`Graph::export_obligations`]), temporally gated nodes, nodes
    /// a `When` gate is holding, nodes not up to date, and every node that
    /// reads a node left out.
    pub fn export_settled(&self) -> SettledParts<K, V> {
        let included = self.exportable();
        let nodes = included.iter().map(|node| self.settled(*node)).collect();
        SettledParts {
            revision: self.branch.revision,
            nodes,
        }
    }

    fn exportable(&self) -> BTreeSet<usize> {
        let mut included: BTreeSet<usize> = (0..self.branch.slots.len())
            .filter(|node| self.exports_alone(*node))
            .collect();
        loop {
            let reads_left_out = |node: &usize| {
                self.branch.slots[*node].deps.iter().any(|dep| match dep {
                    Dep::Node { node, .. } => !included.contains(node),
                    _ => false,
                })
            };
            let dropped: Vec<usize> = included.iter().copied().filter(reads_left_out).collect();
            if dropped.is_empty() {
                return included;
            }
            for node in dropped {
                included.remove(&node);
            }
        }
    }

    /// Whether `node`'s own state can be exported, whatever it reads.
    fn exports_alone(&self, node: usize) -> bool {
        if self.schema.is_removed(node) {
            return false;
        }
        let Some(derived) = self.schema.derived(node) else {
            return true;
        };
        let slot = &self.branch.slots[node];
        !self.branch.marks[node]
            && slot.evaluated
            && !slot.held
            && slot.wake.is_none()
            && derived.mode() != EvaluationMode::Async
            && !matches!(derived.condition, Some(Condition::Temporal(_)))
    }

    fn settled(&self, node: usize) -> SettledNode<K, V> {
        let slot = &self.branch.slots[node];
        let reads = slot.deps.iter().map(|dep| self.settled_read(dep)).collect();
        SettledNode {
            node: self.id(node),
            value: slot.value.clone(),
            changed: slot.stamps.exact,
            changed_beyond_tolerance: slot.stamps.tolerant,
            anchor: slot.anchor.clone(),
            reads,
        }
    }

    fn settled_read(&self, dep: &Dep<K>) -> SettledRead<K> {
        match dep {
            Dep::Node {
                node,
                seen,
                tolerant,
            } => SettledRead::Node {
                node: self.id(*node),
                seen: *seen,
                tolerant: *tolerant,
            },
            Dep::Row {
                source,
                key,
                aspects,
                present,
                ..
            } => SettledRead::Row {
                source: SourceId::new(*source),
                key: key.clone(),
                aspects: *aspects,
                present: *present,
            },
            Dep::Range {
                source,
                low,
                high,
                seen,
            } => SettledRead::Range {
                source: SourceId::new(*source),
                low: low.clone(),
                high: high.clone(),
                count: seen.count(),
                newest: seen.max_stamp(),
            },
        }
    }
}
