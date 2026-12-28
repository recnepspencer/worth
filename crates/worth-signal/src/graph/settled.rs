//! A graph's settled nodes as plain data, so a graph reopened cold starts
//! them clean: their outputs, when those last changed, and exactly what each
//! last read. [`Graph::hydrate_settled`] takes them back.

use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use worth_ptree::RegionLaw;

use worth_id::Stamp;

use crate::graph::bounds::{GraphKey, GraphRow, GraphStore, GraphValue};
use crate::graph::dependency::{Dep, RangeKeys};
use crate::graph::edges::upstream_nodes;
use crate::graph::node::{EvaluationMode, NodeId};
use crate::graph::regions::NoRegions;
use crate::graph::source::SourceId;
use crate::graph::Graph;

// v2-guard: plain-data
/// The settled nodes of a graph at `revision`, as plain data, for
/// persistence. Every input is included, and every derived node that was
/// up to date and reads only nodes included.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SettledParts<K, V, G: RegionLaw = NoRegions> {
    /// The revision the nodes are settled at.
    pub revision: Stamp,
    /// In node order as exported.
    pub nodes: Vec<SettledNode<K, V, G>>,
}

// v2-guard: plain-data
/// Exported state with borrowed outputs and a stream of reads. Consumers
/// that keep another representation can build it in a single pass.
pub struct SettledOutput<'a, V, I> {
    pub node: NodeId,
    pub shape: SettledShape,
    pub value: Option<&'a V>,
    pub changed: Stamp,
    pub changed_beyond_tolerance: Stamp,
    pub anchor: Option<&'a V>,
    pub reads: I,
}

// v2-guard: plain-data
/// One settled node.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SettledNode<K, V, G: RegionLaw = NoRegions> {
    pub node: NodeId,
    /// What the node was declared as; hydration refuses a node declared
    /// otherwise.
    pub shape: SettledShape,
    pub value: Option<V>,
    /// When the output last changed.
    pub changed: Stamp,
    /// When it last changed beyond the node's tolerance.
    pub changed_beyond_tolerance: Stamp,
    /// The output tolerant readers last saw change.
    pub anchor: Option<V>,
    /// What its last evaluation read, in read order; none for an input.
    pub reads: Vec<SettledRead<K, G>>,
}

// v2-guard: plain-data
/// What a settled node was declared as.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SettledShape {
    Input,
    Derived { mode: EvaluationMode },
}

/// One read a settled node's last evaluation made. A row or range read is
/// as of the parts' revision.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SettledRead<K, G: RegionLaw = NoRegions> {
    /// The output of `node`, which last changed at `seen` as the reader
    /// sees it, exactly or within tolerance.
    Node {
        node: NodeId,
        seen: Stamp,
        tolerant: bool,
    },
    /// The row at `key`, stamped `seen` when read; `None` if absent.
    Row {
        source: SourceId,
        key: K,
        seen: Option<Stamp>,
    },
    /// The rows from `low` to `high`: `count` of them, the newest written
    /// at `newest`; of their produced keys, only those alike `part` when it
    /// is named were read.
    Range {
        source: SourceId,
        keys: Arc<RangeKeys<K>>,
        count: u64,
        newest: Option<Stamp>,
    },
    /// Every row that lay, or could have come to lie, in `region`.
    Region {
        source: SourceId,
        region: Arc<G::Region>,
    },
}

impl<K: GraphKey, V: GraphValue, R: GraphRow, N: GraphStore<K, R>, G: RegionLaw>
    Graph<K, V, R, N, G>
{
    /// The dependencies recorded by the last evaluation, in read order.
    /// A commit fence needs the observed keys, without reading their
    /// current values again as a diagnostic explanation would.
    pub fn recorded_reads(
        &self,
        node: NodeId,
    ) -> Result<impl Iterator<Item = SettledRead<K, G>> + '_, crate::Error> {
        self.check(node)?;
        let slot = self
            .branch
            .slots
            .get(node.index())
            .ok_or(crate::Error::UnknownNode { node })?;
        Ok(slot.deps.observed().map(|dep| self.settled_read(&dep)))
    }

    /// Every input and every up-to-date derived node whose output is a
    /// function of its reads and its history, as plain data. Left out, and
    /// so recomputed after a reopen: async nodes (their obligations export
    /// through [`Graph::export_obligations`]), temporally gated nodes, nodes
    /// a `when` gate is holding, nodes not up to date, and every node that
    /// reads a node left out.
    pub fn export_settled(&self) -> SettledParts<K, V, G> {
        self.parts_of(None::<[NodeId; 0]>)
    }

    /// [`Graph::export_settled`] restricted to `nodes`: each node named
    /// that the whole export would include, once, in node order, and
    /// nothing else. A node not up to date, removed, never this graph's, or
    /// left out of the whole export for itself or for what it reads, is
    /// left out here too. Walks only up the node reads of the nodes named,
    /// each node once, and never visits the rest of the graph, so a
    /// checkpoint that exports just the nodes it settled costs what those
    /// nodes and their upstream cost, whatever the node count.
    pub fn export_settled_nodes(
        &self,
        nodes: impl IntoIterator<Item = NodeId>,
    ) -> SettledParts<K, V, G> {
        self.parts_of(Some(nodes))
    }

    /// Stream the same nodes as a whole export (None) or restricted export
    /// (Some), in node order, without allocating a read list for each.
    pub fn settled_outputs(
        &self,
        nodes: Option<impl IntoIterator<Item = NodeId>>,
    ) -> impl Iterator<Item = SettledOutput<'_, V, impl Iterator<Item = SettledRead<K, G>> + '_>> + '_
    {
        let included = match nodes {
            None => self.exportable(),
            Some(nodes) => self.exportable_subset(nodes),
        };
        included.into_iter().filter_map(|node| self.settled(node))
    }

    fn exportable_subset(&self, nodes: impl IntoIterator<Item = NodeId>) -> Vec<usize> {
        let named: BTreeSet<usize> = nodes
            .into_iter()
            .filter(|node| self.check(*node).is_ok())
            .map(NodeId::index)
            .collect();
        let mut verdicts = BTreeMap::new();
        named
            .into_iter()
            .filter(|node| self.exports_through(*node, &mut verdicts))
            .collect()
    }

    fn parts_of(&self, nodes: Option<impl IntoIterator<Item = NodeId>>) -> SettledParts<K, V, G> {
        SettledParts {
            revision: self.branch.revision,
            nodes: self
                .settled_outputs(nodes)
                .map(|output| SettledNode {
                    node: output.node,
                    shape: output.shape,
                    value: output.value.cloned(),
                    changed: output.changed,
                    changed_beyond_tolerance: output.changed_beyond_tolerance,
                    anchor: output.anchor.cloned(),
                    reads: output.reads.collect(),
                })
                .collect(),
        }
    }

    /// The nodes to export, in node order: those that can export alone,
    /// less everything downstream of one that cannot, found by one walk
    /// over dependents from the nodes left out, each node and edge once.
    fn exportable(&self) -> Vec<usize> {
        let count = self.branch.slots.len();
        let mut included: Vec<bool> = (0..count).map(|node| self.exports_alone(node)).collect();
        let mut left_out = nodes_where(&included, false);
        while let Some(node) = left_out.pop() {
            for reader in self.branch.dependents.of(node) {
                // Every reader is a node, so it has a verdict.
                if let Some(verdict) = included.get_mut(reader)
                    && *verdict
                {
                    *verdict = false;
                    left_out.push(reader);
                }
            }
        }
        nodes_where(&included, true)
    }

    /// Whether `root` exports with everything it reads: one walk up its
    /// node reads, keeping each node's verdict in `verdicts` so no node is
    /// judged twice across calls. A node on the walk is provisionally left
    /// out until its reads are judged; only a cycle, which no settled node
    /// reads through, could see that.
    fn exports_through(&self, root: usize, verdicts: &mut BTreeMap<usize, bool>) -> bool {
        let mut walk = vec![(root, false)];
        while let Some((node, reads_judged)) = walk.pop() {
            let upstream = || {
                let slot = self.branch.slots.get(node);
                slot.map(|slot| upstream_nodes(&slot.deps.targets))
                    .unwrap_or_default()
            };
            if reads_judged {
                let all = upstream().iter().all(|up| verdicts.get(up) == Some(&true));
                verdicts.insert(node, all);
                continue;
            }
            let Entry::Vacant(verdict) = verdicts.entry(node) else {
                continue;
            };
            verdict.insert(false);
            if self.exports_alone(node) {
                walk.push((node, true));
                let unjudged = upstream()
                    .into_iter()
                    .filter(|up| !verdicts.contains_key(up));
                walk.extend(unjudged.map(|up| (up, false)));
            }
        }
        verdicts.get(&root) == Some(&true)
    }

    /// What `node` is declared as.
    pub(super) fn shape(&self, node: usize) -> SettledShape {
        match self.schema.derived(node) {
            None => SettledShape::Input,
            Some(derived) => SettledShape::Derived {
                mode: derived.mode(),
            },
        }
    }

    /// Whether `node`'s own state can be exported, whatever it reads.
    pub(super) fn exports_alone(&self, node: usize) -> bool {
        if self.schema.is_removed(node) {
            return false;
        }
        let Some(derived) = self.schema.derived(node) else {
            return true;
        };
        let Some(slot) = self.branch.slots.get(node) else {
            return false;
        };
        !self.branch.marks[node]
            && slot.evaluated
            && !slot.held
            && slot.prior().is_none()
            && slot.wake().is_none()
            && derived.mode() != EvaluationMode::Async
            && derived.temporal.is_none()
    }

    /// The exported state of `node`; `None` for a slot past the end, which
    /// no exported node is.
    fn settled(
        &self,
        node: usize,
    ) -> Option<SettledOutput<'_, V, impl Iterator<Item = SettledRead<K, G>> + '_>> {
        let slot = self.branch.slots.get(node)?;
        let reads = slot.deps.observed().map(|dep| self.settled_read(&dep));
        Some(SettledOutput {
            node: self.id(node),
            shape: self.shape(node),
            value: slot.value.as_ref(),
            changed: self.stamps(node).exact,
            changed_beyond_tolerance: self.stamps(node).tolerant,
            anchor: slot.anchor(),
            reads,
        })
    }

    fn settled_read(&self, dep: &Dep<K, G>) -> SettledRead<K, G> {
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
            Dep::Row { source, key, seen } => SettledRead::Row {
                source: SourceId::new(*source),
                key: key.clone(),
                seen: *seen,
            },
            Dep::Range { source, keys, seen } => SettledRead::Range {
                source: SourceId::new(*source),
                keys: keys.clone(),
                count: seen.count(),
                newest: seen.max_stamp(),
            },
            Dep::Region { source, region } => SettledRead::Region {
                source: SourceId::new(*source),
                region: Arc::clone(region),
            },
        }
    }
}

/// The nodes whose entry in `flags` is `flag`, in node order.
fn nodes_where(flags: &[bool], flag: bool) -> Vec<usize> {
    flags
        .iter()
        .enumerate()
        .filter(|(_, at)| **at == flag)
        .map(|(node, _)| node)
        .collect()
}
