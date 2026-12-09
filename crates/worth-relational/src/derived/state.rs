//! One branch head's derived state: a long-lived `worth-signal` graph whose
//! one row source is the head's own paged row tree, with one node per
//! derived output target — a declaration and an entity of its table — and
//! the maps between nodes and targets. Cloning forks it in O(1): the graph,
//! its source tree and both maps are persistent and share every page until
//! one side writes.

use std::collections::BTreeMap;
use std::sync::Arc;

use worth_id::{EntityId, Stamp};
use worth_ptree::{Count, CountAndMaxStamp, HeapNodeStore, PTree};
use worth_signal::{Batch, FreshNode, Graph, NodeId, Reads, SourceId};

use super::fault::signal;
use super::parts::{Dirty, PartsTree};
use super::persist::{Base, Read, Settled};
use super::reads::DerivedReads;
use crate::constraints::Placement;
use crate::pages::PagedTreeStore;
use crate::rows::RESERVED_CLUSTERS;
use crate::rows::{RowChange, RowKey, RowSpace, RowVersion, Scope, SystemCluster, AUTHORED};
use crate::schema::{DerivedOutput, Schema};
use crate::Error;

pub(crate) type RowStore = PagedTreeStore<RowKey, RowVersion, CountAndMaxStamp>;
/// A producer's answer: its output, or why it refused its inputs.
pub(crate) type Produced = Result<DerivedOutput, String>;
pub(crate) type DerivedGraph = Graph<RowKey, Produced, RowVersion, RowStore>;
type GraphReads<'g> = Reads<'g, RowKey, Produced, RowVersion, RowStore>;

/// One output: the index of its declaration and the entity it belongs to.
pub(crate) type Target = (u32, EntityId);

type NodesByTarget = PTree<Target, NodeId, Count, HeapNodeStore>;
type TargetsByNode = PTree<NodeId, Target, Count, HeapNodeStore>;
type Unsettled = PTree<NodeId, (), Count, HeapNodeStore>;

#[derive(Clone)]
pub(crate) struct DerivedState {
    pub(crate) graph: DerivedGraph,
    pub(crate) source: SourceId,
    nodes: NodesByTarget,
    targets: TargetsByNode,
    /// Settled targets a reopen could not check against unreadable pages:
    /// declared only once a commit touches what they read.
    pub(super) deferred: Arc<BTreeMap<Target, Settled>>,
    /// The parts tree this head was last persisted as or hydrated from.
    pub(super) base: Option<PartsTree>,
    /// Targets whose settled state may differ from `base`.
    dirty: Dirty,
    /// Nodes declared or marked since the graph last settled: the next
    /// settlement evaluates them, so it fences their reads too.
    unsettled: Unsettled,
}

impl DerivedState {
    /// A graph over `rows` with no node yet, at the rows' newest stamp.
    pub(crate) fn fresh(rows: &RowSpace) -> Result<Self, Error> {
        let mut graph = DerivedGraph::new();
        if let Some(newest) = rows.tree().summary().max_stamp() {
            graph.commit(newest, Batch::new()).map_err(signal)?;
        }
        let source = graph.add_source(rows.tree().clone()).map_err(signal)?;
        Ok(Self {
            graph,
            source,
            nodes: PTree::new(HeapNodeStore::new()),
            targets: PTree::new(HeapNodeStore::new()),
            deferred: Arc::default(),
            base: None,
            dirty: PTree::new(HeapNodeStore::new()),
            unsettled: PTree::new(HeapNodeStore::new()),
        })
    }

    /// A graph over `rows` with an unsettled node for every target the
    /// rows hold: nothing evaluates until the next settlement, which then
    /// evaluates them all. The reconstructive lane, taken when no settled
    /// state of the head survives.
    pub(crate) fn rebuilt(schema: &Schema, rows: &RowSpace) -> Result<Self, Error> {
        let mut state = Self::fresh(rows)?;
        for target in targets_of(schema, rows)? {
            state.declare(schema, target)?;
        }
        Ok(state)
    }

    /// The graph's revision.
    pub(crate) fn revision(&self) -> Stamp {
        self.graph.revision()
    }

    pub(crate) fn node_of(&self, target: Target) -> Option<NodeId> {
        let Ok(found) = self.nodes.get(&target);
        found.map(|node| *node)
    }

    pub(crate) fn target_of(&self, node: NodeId) -> Option<Target> {
        let Ok(found) = self.targets.get(&node);
        found.map(|target| *target)
    }

    /// Every target, in target order, with its node.
    pub(crate) fn all_targets(&self) -> Vec<(Target, NodeId)> {
        let mut all = Vec::with_capacity(self.nodes.len());
        let Ok(_) = self.nodes.visit(
            ..,
            |_| true,
            |target, node| {
                all.push((*target, *node));
            },
        );
        all
    }

    /// Declares the unsettled node computing `target`.
    pub(crate) fn declare(&mut self, schema: &Schema, target: Target) -> Result<NodeId, Error> {
        let (decl, entity) = target;
        let producer = schema
            .derived()
            .get(decl as usize)
            .ok_or(Error::Schema("a derived target names no declaration"))?
            .producer
            .clone();
        let source = self.source;
        let node = self
            .graph
            .add(FreshNode::new(move |reads: &mut GraphReads<'_>| {
                let mut tracked = DerivedReads::new(reads, source);
                match producer(&mut tracked, entity) {
                    Ok(output) => Ok(Ok(output)),
                    Err(error) => error.into_output(),
                }
            }))
            .map_err(signal)?;
        let Ok(nodes) = self.nodes.insert(target, node);
        let Ok(targets) = self.targets.insert(node, target);
        (self.nodes, self.targets) = (nodes, targets);
        self.touch(target);
        self.unsettle(node);
        Ok(node)
    }

    /// Notes that `node` waits for the next settlement.
    pub(super) fn unsettle(&mut self, node: NodeId) {
        let Ok(unsettled) = self.unsettled.insert(node, ());
        self.unsettled = unsettled;
    }

    /// Notes that `node` holds a settled state the graph admitted.
    pub(super) fn admitted(&mut self, node: NodeId) {
        let Ok(unsettled) = self.unsettled.remove(&node);
        self.unsettled = unsettled;
    }

    /// Every node waiting for the next settlement, in node order.
    pub(super) fn unsettled(&self) -> Vec<NodeId> {
        let mut nodes = Vec::with_capacity(self.unsettled.len());
        let Ok(_) = self
            .unsettled
            .visit(.., |_| true, |node, ()| nodes.push(*node));
        nodes
    }

    pub(super) fn has_unsettled(&self) -> bool {
        !self.unsettled.is_empty()
    }

    /// The graph settled every node that waited: each one's target may now
    /// differ from the parts tree this head stands on.
    pub(super) fn settled_all(&mut self) {
        for node in self.unsettled() {
            if let Some(target) = self.target_of(node) {
                self.touch(target);
            }
        }
        self.unsettled = PTree::new(HeapNodeStore::new());
    }

    /// Notes that `target`'s settled state may have changed since `base`.
    pub(super) fn touch(&mut self, target: Target) {
        if self.base.is_some() {
            let Ok(dirty) = self.dirty.insert(target, ());
            self.dirty = dirty;
        }
    }

    pub(super) fn dirty_targets(&self) -> Vec<Target> {
        let mut dirty = Vec::with_capacity(self.dirty.len());
        let Ok(_) = self
            .dirty
            .visit(.., |_| true, |target, ()| dirty.push(*target));
        dirty
    }

    /// The parts tree this head stands on with the targets that differ.
    pub(super) fn base(&self) -> Base {
        self.base.clone().map(|tree| (tree, self.dirty.clone()))
    }

    /// Stands this head on `base`, `unsettled` differing from it too.
    pub(super) fn stand_on(&mut self, base: Base, unsettled: Vec<Target>) {
        let (tree, dirty) = match base {
            Some((tree, dirty)) => (Some(tree), dirty),
            None => (None, PTree::new(HeapNodeStore::new())),
        };
        (self.base, self.dirty) = (tree, dirty);
        unsettled.into_iter().for_each(|target| self.touch(target));
    }

    /// Keeps `target` settled as `settled` without declaring it.
    pub(super) fn defer(&mut self, target: Target, settled: Settled) {
        Arc::make_mut(&mut self.deferred).insert(target, settled);
    }

    /// Takes every deferred target `changes` touch, delete or whose output
    /// they overwrite: those whose entity they delete are dropped, the rest
    /// answered to declare.
    pub(super) fn wake(&mut self, schema: &Schema, changes: &[&RowChange]) -> Vec<Target> {
        if self.deferred.is_empty() {
            return Vec::new();
        }
        let touched = |settled: &Settled| {
            settled.reads.iter().any(|read| {
                changes.iter().any(|change| match read {
                    Read::Row { key, .. } => *key == change.key,
                    Read::Range { low, high, .. } => (*low..=*high).contains(&change.key),
                })
            })
        };
        let branch = |change: &&RowChange, entity: EntityId| {
            change.key.entity() == entity && change.key.scope() == Scope::Branch
        };
        let deleted = |entity: EntityId| {
            changes.iter().any(|change| {
                branch(change, entity)
                    && change.after.is_none()
                    && change.key.cluster() == SystemCluster::Directory.id()
            })
        };
        let overwritten = |(decl, entity): Target| {
            let output = schema.derived().get(decl as usize).map(|d| d.output);
            changes.iter().any(|change| {
                branch(change, entity)
                    && change.phase == AUTHORED
                    && change.key.cluster() < RESERVED_CLUSTERS
                    && output == Some(change.key.aspect())
            })
        };
        let woken: Vec<Target> = self
            .deferred
            .iter()
            .filter(|(target, settled)| {
                touched(settled) || deleted(target.1) || overwritten(**target)
            })
            .map(|(target, _)| *target)
            .collect();
        let deferred = Arc::make_mut(&mut self.deferred);
        woken
            .iter()
            .for_each(|target| drop(deferred.remove(target)));
        let mut declare = Vec::with_capacity(woken.len());
        for target in woken {
            self.touch(target);
            if !deleted(target.1) {
                declare.push(target);
            }
        }
        declare
    }

    /// Forgets `node` once a commit removed it from the graph; a node
    /// declared to replace it keeps its target.
    pub(crate) fn forget(&mut self, node: NodeId) {
        let Some(target) = self.target_of(node) else {
            return;
        };
        let Ok(targets) = self.targets.remove(&node);
        self.targets = targets;
        self.touch(target);
        self.admitted(node);
        if self.node_of(target) == Some(node) {
            let Ok(nodes) = self.nodes.remove(&target);
            self.nodes = nodes;
        }
    }
}

/// Every target `rows` hold: each declaration with each entity of its
/// table, from the entity directory.
pub(crate) fn targets_of(schema: &Schema, rows: &RowSpace) -> Result<Vec<Target>, Error> {
    let decls = schema.derived();
    let tables = decls
        .iter()
        .map(|decl| schema.derived_table(decl))
        .collect::<Result<Vec<_>, Error>>()?;
    let mut targets = Vec::new();
    let directory = RowKey::cluster_range(Scope::Branch, SystemCluster::Directory.id());
    let mut corrupt = None;
    rows.scan(&directory, |key, row| {
        if let Err(error) = Placement::decode(row.cell()) {
            corrupt.get_or_insert(error);
        }
        for (decl, table) in tables.iter().enumerate() {
            if key.entity().table() == *table {
                targets.push((decl as u32, key.entity()));
            }
        }
    })?;
    if let Some(error) = corrupt {
        return Err(error);
    }
    targets.sort_unstable();
    Ok(targets)
}
