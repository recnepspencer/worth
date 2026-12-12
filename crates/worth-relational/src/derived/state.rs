//! One branch head's derived state: a long-lived `worth-signal` graph whose
//! one row source is the head's own paged row tree, with one node per
//! derived output target — a declaration and an entity of its table — and
//! the maps between nodes and targets. Each node produces its target's
//! output row, so a producer reading another output reads its node.
//! Cloning forks it in O(1): the graph, its source tree and both maps are
//! persistent and share every page until one side writes.

use std::collections::BTreeMap;
use std::sync::Arc;

use sha2::{Digest, Sha256};
use worth_id::{u32_to_usize, usize_to_u64, EntityId, Stamp};
use worth_ptree::{Count, HeapNodeStore, PTree};
use worth_signal::{Batch, FreshNode, Graph, NodeId, Reads, SourceId};
use worth_value::{BlobRef, Value};

use super::fault::signal;
use super::parts::{Dirty, PartsTree};
use super::persist::{Base, Deferred, Read, Settled};
use crate::rows::{
    directory_key, DirectoryRow, RowChange, RowKey, RowSpace, RowVersion, Scope, SystemCluster,
    AUTHORED, RESERVED_CLUSTERS,
};
use crate::schema::{row_layout, DerivedOutput, DerivedReads, Produced, RowStore, Schema};
use crate::Error;

pub(crate) type DerivedGraph = Graph<RowKey, Produced, RowVersion, RowStore>;
type GraphReads<'g> = Reads<'g, RowKey, Produced, RowVersion, RowStore>;

/// One output: the index of its declaration and the entity it belongs to.
pub(crate) type Target = (u32, EntityId);

/// Each derived declaration with its number, the `u32` a target names it by.
pub(crate) fn decl_numbers<T>(decls: &[T]) -> impl Iterator<Item = (u32, &T)> {
    (0..=u32::MAX).zip(decls)
}

type NodesByTarget = PTree<Target, NodeId, Count, HeapNodeStore>;
/// Each node's target and the output row it produces.
type TargetsByNode = PTree<NodeId, (Target, RowKey), Count, HeapNodeStore>;

#[derive(Clone)]
pub(crate) struct DerivedState {
    pub(crate) graph: DerivedGraph,
    pub(crate) source: SourceId,
    nodes: NodesByTarget,
    targets: TargetsByNode,
    /// Settled targets a reopen could not check against unreadable pages:
    /// declared only once a commit touches what they read.
    pub(super) deferred: Arc<BTreeMap<Target, Deferred>>,
    /// The parts tree this head was last persisted as or hydrated from.
    pub(super) base: Option<PartsTree>,
    /// Targets whose settled state may differ from `base`.
    dirty: Dirty,
}

impl DerivedState {
    /// A graph over `rows` with no node yet, at the rows' newest stamp.
    pub(crate) fn fresh(rows: &RowSpace) -> Result<Self, Error> {
        let mut graph = DerivedGraph::new();
        if let Some(newest) = rows.tree().summary().max_stamp() {
            graph.commit(newest, Batch::new()).map_err(signal)?;
        }
        let source = graph
            .add_source_with(rows.tree().clone(), row_layout())
            .map_err(signal)?;
        Ok(Self {
            graph,
            source,
            nodes: PTree::new(HeapNodeStore::new()),
            targets: PTree::new(HeapNodeStore::new()),
            deferred: Arc::default(),
            base: None,
            dirty: PTree::new(HeapNodeStore::new()),
        })
    }

    /// A graph over `rows` with an unsettled node for every target the
    /// rows hold: nothing evaluates until the next settlement, which then
    /// evaluates them all. The reconstructive lane, taken when no settled
    /// state of the head survives.
    pub(super) fn rebuilt(schema: &Schema, rows: &RowSpace) -> Result<Self, Error> {
        let mut state = Self::fresh(rows)?;
        for target in targets_of(schema, rows)? {
            state.declare(schema, rows, target)?;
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
        found.map(|found| found.0)
    }

    /// The output row `node` produces.
    pub(crate) fn output_of(&self, node: NodeId) -> Option<RowKey> {
        let Ok(found) = self.targets.get(&node);
        found.map(|found| found.1)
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

    /// Declares the unsettled node computing `target`, the producer of its
    /// output row: `rows` place the target's entity, which must exist.
    pub(crate) fn declare(
        &mut self,
        schema: &Schema,
        rows: &RowSpace,
        target: Target,
    ) -> Result<NodeId, Error> {
        let (decl, entity) = target;
        let declared = schema
            .derived()
            .get(u32_to_usize(decl))
            .ok_or(Error::Schema("a derived target names no declaration"))?;
        let placement = rows
            .get(&directory_key(entity))?
            .map(|atom| DirectoryRow::decode(atom.cell()))
            .transpose()?
            .ok_or(Error::UnknownEntity(entity))?;
        let output = super::advance::output_key(schema, rows, declared, placement, entity)?;
        let (producer, source) = (declared.producer.clone(), self.source);
        let (schema, written) = (schema.clone(), declared.output);
        let node = FreshNode::new(move |reads: &mut GraphReads<'_>| {
            let mut tracked = DerivedReads::new(reads, source, (entity, written), &schema);
            match producer(&mut tracked, entity) {
                Ok(output) => Ok(Ok(output)),
                Err(error) => error.into_output(),
            }
        });
        let node = self
            .graph
            .add(node.produces(source, output, output_row))
            .map_err(|error| super::advance::declaration_error(output, error))?;
        let Ok(nodes) = self.nodes.insert(target, node);
        let Ok(targets) = self.targets.insert(node, (target, output));
        (self.nodes, self.targets) = (nodes, targets);
        // A declared target settles from its node, never from a deferred
        // state.
        if self.deferred.contains_key(&target) {
            Arc::make_mut(&mut self.deferred).remove(&target);
        }
        self.touch(target);
        Ok(node)
    }

    /// Every node waiting for the next settlement — declared, marked by a
    /// commit, or hydrated unsettled — in node order, as the graph's own
    /// marked set holds them: O(m log m) for m marked, whatever the size.
    pub(crate) fn unsettled(&self) -> Vec<NodeId> {
        self.graph.marked()
    }

    /// Whether any node waits for the next settlement: one comparison.
    pub(super) fn has_unsettled(&self) -> bool {
        self.graph.has_marked()
    }

    /// Notes that `target`'s settled state may have changed since `base`.
    pub(crate) fn touch(&mut self, target: Target) {
        if self.base.is_some() && matches!(self.dirty.get(&target), Ok(None)) {
            let Ok(dirty) = self.dirty.insert(target, ());
            self.dirty = dirty;
        }
    }

    pub(super) fn dirty_targets(&self) -> Vec<(Target, Option<NodeId>)> {
        let mut dirty = Vec::with_capacity(self.dirty.len());
        let Ok(_) = self.dirty.visit(
            ..,
            |_| true,
            |target, ()| dirty.push((*target, self.node_of(*target))),
        );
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

    pub(super) fn defer(&mut self, target: Target, held: Deferred) {
        Arc::make_mut(&mut self.deferred).insert(target, held);
    }

    /// Only a disclosed input can ask whether its producer was deferred.
    pub(crate) fn check_producer(&self, schema: &Schema, key: RowKey) -> Result<(), Error> {
        if !self.deferred.is_empty()
            && let Some((decl, _)) =
                decl_numbers(schema.derived()).find(|(_, d)| d.output() == key.aspect())
            && let Some(held) = self.deferred.get(&(decl, key.entity()))
        {
            return Err(Error::Store(held.fault.clone()));
        }
        Ok(())
    }

    /// Readers missing from the reverse indexes. The view must check
    /// each reader's disclosure before reporting its fault.
    pub(crate) fn deferred_readers(
        &self,
        key: RowKey,
    ) -> impl Iterator<Item = (Target, &worth_store::Error)> {
        self.deferred.iter().filter_map(move |(target, held)| {
            reads_touch(&held.settled, &key, |part| part.aspect() == key.aspect())
                .then_some((*target, &held.fault))
        })
    }

    /// Takes every deferred target `changes` touch, delete or whose output
    /// they overwrite: those whose entity they delete are dropped, the rest
    /// answered to declare.
    pub(super) fn wake(&mut self, schema: &Schema, changes: &[&RowChange]) -> Vec<Target> {
        if self.deferred.is_empty() {
            return Vec::new();
        }
        let touched = |settled: &Settled| {
            changes
                .iter()
                .any(|change| reads_touch(settled, &change.key, |_| true))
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
            let output = schema.derived().get(u32_to_usize(decl)).map(|d| d.output);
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
            .filter(|(target, held)| {
                touched(&held.settled) || deleted(target.1) || overwritten(**target)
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

    /// Wake deferred targets that read any output of these nodes so they
    /// settle in the pass that changed it.
    pub(crate) fn wake_readers_of(&mut self, nodes: impl Iterator<Item = NodeId>) -> Vec<Target> {
        if self.deferred.is_empty() {
            return Vec::new();
        }
        let outputs: Vec<_> = nodes.filter_map(|node| self.output_of(node)).collect();
        if outputs.is_empty() {
            return Vec::new();
        }
        let woken: Vec<Target> = self
            .deferred
            .iter()
            .filter(|(_, held)| {
                outputs
                    .iter()
                    .any(|key| reads_touch(&held.settled, key, |_| true))
            })
            .map(|(target, _)| *target)
            .collect();
        let deferred = Arc::make_mut(&mut self.deferred);
        woken
            .iter()
            .for_each(|target| drop(deferred.remove(target)));
        woken.iter().for_each(|target| self.touch(*target));
        woken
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
        if self.node_of(target) == Some(node) {
            let Ok(nodes) = self.nodes.remove(&target);
            self.nodes = nodes;
        }
    }
}

/// Invalidation wakes every scan of the bundle. Inspection matches
/// only the requested logical part, as the live graph does.
fn reads_touch(settled: &Settled, key: &RowKey, matches_part: impl Fn(&RowKey) -> bool) -> bool {
    settled.reads.iter().any(|read| match read {
        Read::Row { key: read, .. } | Read::Output { row: read, .. } => read == key,
        Read::Range {
            low, high, part, ..
        } => (*low..=*high).contains(key) && part.as_ref().is_none_or(&matches_part),
    })
}

/// The row an output's producer shows its readers: what its output aspect
/// holds once materialized, or nothing while the producer refuses or
/// produces no row.
fn output_row(produced: &Produced, stamp: Stamp) -> Option<RowVersion> {
    let fields = match produced.as_ref().ok()? {
        DerivedOutput::Inline(fields) => fields.clone(),
        DerivedOutput::Blob(bytes) => vec![Value::blob(blob_ref(bytes))],
        DerivedOutput::Absent => return None,
    };
    Some(RowVersion::Cell {
        stamp,
        cell: fields.into(),
    })
}

/// Every target `rows` hold: each declaration with each entity of its
/// table, from the entity directory.
fn targets_of(schema: &Schema, rows: &RowSpace) -> Result<Vec<Target>, Error> {
    let decls = schema.derived();
    let tables = decls
        .iter()
        .map(|decl| schema.derived_table(decl))
        .collect::<Result<Vec<_>, Error>>()?;
    let mut targets = Vec::new();
    let directory = RowKey::cluster_range(Scope::Branch, SystemCluster::Directory.id());
    let mut corrupt = None;
    rows.scan(&directory, |key, row| {
        if let Err(error) = DirectoryRow::decode(row.cell()) {
            corrupt.get_or_insert(error);
        }
        for (decl, table) in decl_numbers(&tables) {
            if key.entity().table() == *table {
                targets.push((decl, key.entity()));
            }
        }
    })?;
    if let Some(error) = corrupt {
        return Err(error);
    }
    targets.sort_unstable();
    Ok(targets)
}

/// The reference the commit's blob store answers for `bytes` once it
/// stores them, without storing them: a blob's id is the SHA-256 of its
/// bytes.
pub(crate) fn blob_ref(bytes: &[u8]) -> BlobRef {
    let content: [u8; 32] = Sha256::digest(bytes).into();
    BlobRef::new(content, content, usize_to_u64(bytes.len()))
}
