//! One branch head's derived state: a long-lived `worth-signal` graph whose
//! one row source is the head's own paged row tree, with one node per
//! derived output target — a declaration and an entity of its table — and
//! the maps between nodes and targets. Each node produces its target's
//! output row, so a producer reading another output reads its node.
//! Cloning forks it in O(1): the graph, its source tree and both maps are
//! persistent and share every page until one side writes.

use std::collections::BTreeMap;
use std::sync::Arc;

use worth_id::{EntityId, Stamp};
use worth_ptree::{Count, Edit, HeapNodeStore, PTree};
use worth_signal::{Batch, Graph, NodeId, Reads, SettledRead, Signal, SourceId};
use worth_value::InlineBytes;

use super::fault::signal;
use super::persist::Deferred;
pub(crate) use super::target::{Target, TargetSet};
use super::wave::WaveWork;
use crate::indexes::Probes;
use crate::regions::{Lane, RowRegion, RowRegions};
use crate::rows::{
    directory_key, DirectoryRow, RowKey, RowSpace, RowVersion, Scope, SystemCluster,
};
use crate::schema::{row_layout, DerivedReads, ProbeRows, Produced, RowStore, Schema};
use crate::Error;

pub(crate) type DerivedGraph = Graph<RowKey, Produced, RowVersion, RowStore, RowRegions>;
pub(super) type GraphReads<'g> = Reads<'g, RowKey, Produced, RowVersion, RowStore, RowRegions>;

type NodesByTarget = PTree<Target, NodeId, Count, HeapNodeStore>;
/// Each node's target, output row, bound evaluator, and optional dynamic child spec.
pub(crate) type ChildSpec = Option<(InlineBytes, InlineBytes)>;
type TargetsByNode = PTree<NodeId, (Target, RowKey, Bound, ChildSpec), Count, HeapNodeStore>;
type Bound = Arc<
    dyn Fn(
            &mut GraphReads<'_>,
            Option<(&RowSpace, &crate::indexes::IndexSet)>,
            Option<&crate::schema::Parent>,
        ) -> Result<(Produced, Probes), worth_signal::Pending>
        + Send
        + Sync,
>;

#[derive(Clone)]
pub struct DerivedState {
    pub(super) schema: Schema,
    pub(crate) graph: DerivedGraph,
    pub(crate) source: SourceId,
    pub(crate) footprints: super::wave::FootprintIndex,
    nodes: NodesByTarget,
    targets: TargetsByNode,
    /// Settled targets a reopen could not check against unreadable pages:
    /// declared only once a commit touches what they read.
    pub(super) deferred: Arc<BTreeMap<Target, Deferred>>,
    pub(super) backing: Option<Box<super::backing::Backing>>,
    /// What the head settled for each target, or `None` for a graph
    /// rebuilt from rows, which knows no child its parents had published.
    pub(super) settled_head: Option<super::parts::PartsTree>,
    /// Whether rows that keyed children emitted may outlive the graph that
    /// knew them, until a settlement compares both.
    pub(crate) unowned_rows: bool,
    /// Targets declared, forgotten or settled since the last capture.
    pub(crate) changed_targets: TargetSet,
    /// Only unpublished answers and gesture frames owe a callback debit.
    pub(crate) costs: Option<BTreeMap<Target, Option<worth_exec::CostRecord>>>,
    /// Nodes forgotten since the ready set last looked.
    pub(crate) departed: Vec<NodeId>,
    /// In-flight parent -> child membership and child -> emitted rows caches
    /// for dynamic keyed child nodes during one commit's settlement waves.
    pub(super) prior_children: super::children::Prior<crate::schema::Children>,
    pub(super) prior_rows: super::children::Prior<crate::schema::EmittedRows>,
}

impl DerivedState {
    /// A graph over `rows` with no node yet, at the rows' newest stamp.
    pub(crate) fn fresh(schema: &Schema, rows: &RowSpace) -> Result<Self, Error> {
        let mut graph = DerivedGraph::new();
        if let Some(newest) = rows.tree().summary().max_stamp() {
            graph.commit(newest, Batch::new()).map_err(signal)?;
        }
        let source = graph
            .add_source_with(rows.tree().clone(), row_layout())
            .map_err(signal)?;
        Ok(Self {
            schema: schema.clone(),
            graph,
            footprints: super::wave::FootprintIndex::new(rows.tree().store().pages()),
            source,
            nodes: PTree::new(HeapNodeStore::new()),
            targets: PTree::new(HeapNodeStore::new()),
            deferred: Arc::default(),
            backing: None,
            settled_head: None,
            unowned_rows: false,
            changed_targets: Default::default(),
            costs: None,
            departed: Vec::new(),
            prior_children: Default::default(),
            prior_rows: Default::default(),
        })
    }

    /// A graph over `rows` with an unsettled node for every target the
    /// rows hold: nothing evaluates until the next settlement, which then
    /// evaluates them all. The reconstructive lane, taken when no settled
    /// state of the head survives.
    pub(crate) fn rebuilt(schema: &Schema, rows: &RowSpace) -> Result<Self, Error> {
        let mut state = Self::fresh(schema, rows)?;
        for target in targets_of(schema, rows)? {
            state.unowned_rows |= schema.numbered(target.0)?.has_children();
            state.declare(schema, rows, target, None)?;
        }
        Ok(state)
    }

    /// The index regions `node`'s last evaluation read, in read order.
    pub(crate) fn regions(
        &self,
        node: NodeId,
    ) -> Result<impl Iterator<Item = Arc<RowRegion>> + '_, Error> {
        let reads = self.graph.recorded_reads(node).map_err(signal)?;
        Ok(reads.filter_map(|read| match read {
            SettledRead::Region { region, .. } => Some(region),
            SettledRead::Row { .. } | SettledRead::Range { .. } | SettledRead::Node { .. } => None,
        }))
    }

    pub(crate) fn record_settlement(
        &self,
        settled: &worth_signal::SettleReport<Produced>,
        report: &mut super::DerivedReport,
        canonical: bool,
        wave: Option<&[(NodeId, WaveWork)]>,
    ) {
        report.evaluated += settled.evaluated();
        report.verified += settled.verified();
        report.range_checks += settled.range_checks();
        if canonical {
            for (nodes, equal) in [(settled.changed(), false), (settled.cut_off_nodes(), true)] {
                for &node in nodes {
                    if let Some(target) = self.target_of(node).filter(|t| t.is_child())
                        && let Ok(decl) = self.schema.numbered(target.0)
                        && let Some(hook) = &decl.on_child_settled
                        && let Some((key, _)) = self.child_spec(node)
                    {
                        hook(key.as_bytes(), equal, self.repeated_reads(target, node));
                    }
                }
            }
            if self.schema.tracing_settlement() {
                let executed = |node, probes: &Probes| {
                    if let Some(target) = self.target_of(node) {
                        self.schema.count((target.0, target.1), |s| {
                            s.executions += 1;
                            s.probe_candidates += probes.candidates;
                            s.probe_hits += probes.hits;
                        });
                    }
                };
                if let Some(records) = wave {
                    for (node, work) in records {
                        if let Some(probes) = &work.probes {
                            executed(*node, probes);
                        }
                    }
                } else {
                    // Eager settlement has no replay path.
                    for &node in settled.changed().iter().chain(settled.cut_off_nodes()) {
                        executed(node, &Probes::default());
                    }
                }
                for &node in settled.cut_off_nodes() {
                    if let Some(target) = self.target_of(node) {
                        self.schema
                            .count((target.0, target.1), |s| s.early_cutoffs += 1);
                    }
                }
            }
        }
    }

    /// The graph's revision.
    pub(crate) fn revision(&self) -> Stamp {
        self.graph.revision()
    }

    pub(crate) fn has_deferred(&self) -> bool {
        !self.deferred.is_empty()
    }

    pub(crate) fn node_of(&self, target: Target) -> Option<NodeId> {
        let Ok(found) = self.nodes.get(&target);
        found.map(|node| *node)
    }

    /// Whether `target` settles rows disclosed by their witnesses, or is an
    /// output of such a row, as the key of an index over several fields is.
    pub(crate) fn witnesses(&self, target: Target) -> bool {
        self.schema.settles_witnessed(target.0) || self.schema.witnessed(target.1.table())
    }

    pub(crate) fn target_of(&self, node: NodeId) -> Option<Target> {
        let Ok(found) = self.targets.get(&node);
        found.map(|found| found.0)
    }

    pub(crate) fn child_spec(&self, node: NodeId) -> Option<(InlineBytes, InlineBytes)> {
        let Ok(found) = self.targets.get(&node);
        found.and_then(|found| found.3.clone())
    }

    /// Every loaded node (root and dynamic children) of `(decl, entity)`.
    pub(crate) fn nodes_of_entity(&self, decl: u32, entity: EntityId, out: &mut Vec<NodeId>) {
        let range = Target::subtree_range(decl, entity);
        let Ok(_) = self.nodes.visit(range, |_| true, |_, n| out.push(*n));
    }

    pub(super) fn bound(&self, node: NodeId) -> Result<Bound, Error> {
        let Ok(found) = self.targets.get(&node);
        found
            .map(|entry| entry.2.clone())
            .ok_or(Error::Corrupt("unbound producer"))
    }

    /// The output row `node` produces.
    pub(crate) fn output_of(&self, node: NodeId) -> Option<RowKey> {
        let Ok(found) = self.targets.get(&node);
        found.map(|found| found.1)
    }

    /// Every target, in target order, with its node.
    pub(crate) fn all_targets(&self) -> Vec<(Target, NodeId)> {
        let mut all = Vec::with_capacity(self.nodes.len());
        let Ok(_) = self.nodes.visit(.., |_| true, |t, n| all.push((*t, *n)));
        all
    }

    /// Declares a dynamic keyed child node with its `(key, payload)` spec.
    pub(crate) fn declare_child(
        &mut self,
        schema: &Schema,
        rows: &RowSpace,
        target: Target,
        key: InlineBytes,
        payload: InlineBytes,
    ) -> Result<NodeId, Error> {
        self.declare(schema, rows, target, Some((key, payload)))
    }

    /// Declares the unsettled node computing `target` (root when `child` is
    /// `None`, or a dynamic keyed child node with `(key, payload)`).
    pub(crate) fn declare(
        &mut self,
        schema: &Schema,
        rows: &RowSpace,
        target: Target,
        child: ChildSpec,
    ) -> Result<NodeId, Error> {
        let Target(decl, entity, _) = target;
        if target.is_child() != child.is_some() {
            return Err(Error::Corrupt("missing dynamic child spec"));
        }
        let declared = schema.numbered(decl)?;
        let output = if target.is_child() {
            RowKey::new(
                Scope::Volatile,
                SystemCluster::Emissions.id(),
                entity,
                declared.output(),
            )
            .with_item(target.2)
        } else {
            let placement = rows
                .get(&directory_key(entity))?
                .map(|atom| DirectoryRow::decode(atom.cell()))
                .transpose()?
                .ok_or(Error::UnknownEntity(entity))?;
            super::advance::output_key(schema, rows, declared, placement, entity)?
        };
        let (producer, source, schema) = (declared.clone(), self.source, schema.clone());
        let (deferred, pages) = (Arc::clone(&self.deferred), rows.pages().clone());
        let child_input = child.clone();
        let bound: Bound = Arc::new(move |reads, roots, parent| {
            let fault = |key| deferred_fault(&deferred, &schema, key);
            let reader = DerivedReads::new(
                (&mut *reads, &pages),
                source,
                parent,
                (entity, producer.output),
                &schema,
                &fault,
            );
            let mut probes = Probes::default();
            let spec = child_input
                .as_ref()
                .map(|(k, p)| (k.as_bytes(), p.as_bytes()));
            let value = if let Some((rows, indexes)) = roots.filter(|_| producer.indexed > 0) {
                let mut probe = |owner, aspect, query, limit, output: ProbeRows<'_>| {
                    let view = (&schema, indexes, rows);
                    let lane = Lane::of(aspect, owner);
                    RowRegion::select(view, lane, query, limit, output, &mut probes)
                };
                let reduce =
                    |slot, owner, key: &[u8]| indexes.reduced(&schema, slot, owner, key, None);
                reader
                    .with_probe(&reduce, &mut probe)
                    .evaluate(&producer, spec)?
            } else {
                reader.evaluate(&producer, spec)?
            };
            Ok((value, probes))
        });
        let compute = bound.clone();
        let node = Signal::derive(move |reads: &mut GraphReads<'_>| {
            compute(reads, None, None).map(|pair| pair.0)
        });
        let node = self
            .graph
            .add(
                node.observed_by(same_scalar)
                    .produces(source, output, output_row),
            )
            .map_err(signal)?;
        let Ok(nodes) = std::mem::take(&mut self.nodes).edit_owned([Edit::Put(target, node)]);
        let Ok(targets) = std::mem::take(&mut self.targets)
            .edit_owned([Edit::Put(node, (target, output, bound, child))]);
        (self.nodes, self.targets) = (nodes, targets);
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
    pub(crate) fn has_unsettled(&self) -> bool {
        self.graph.has_marked()
    }

    pub(crate) fn touch(&mut self, target: Target) {
        self.changed_targets.insert(target);
    }

    /// Forgets `node` once a commit removed it from the graph; a node
    /// declared to replace it keeps its target.
    pub(crate) fn forget(&mut self, node: NodeId) {
        let Some(target) = self.target_of(node) else {
            return;
        };
        let Ok(targets) = std::mem::take(&mut self.targets).edit_owned([Edit::Remove(node)]);
        self.targets = targets;
        self.departed.push(node);
        self.touch(target);
        if self.node_of(target) == Some(node) {
            let Ok(nodes) = std::mem::take(&mut self.nodes).edit_owned([Edit::Remove(target)]);
            self.nodes = nodes;
        }
    }
}

pub(super) fn deferred_fault(
    held: &BTreeMap<Target, Deferred>,
    schema: &Schema,
    key: RowKey,
) -> Option<worth_store::Error> {
    if held.is_empty() {
        return None;
    }
    let (decl, _) = schema.producer(key.aspect())?;
    held.get(&Target::root(decl, key.entity()))
        .map(|part| part.fault.clone())
}

/// Only the scalar or the precise failure is visible through an output key.
pub(super) fn same_scalar(left: &Produced, right: &Produced) -> bool {
    crate::schema::scalar(left) == crate::schema::scalar(right)
}

/// The row an output's producer shows its readers: what its output aspect
/// holds once materialized, or nothing while the producer refuses or
/// produces no row.
fn output_row(produced: &Produced, stamp: Stamp) -> Option<RowVersion> {
    let cell = crate::schema::scalar(produced).ok()?.cell()?.clone();
    Some(RowVersion::Cell { stamp, cell })
}

/// Every target `rows` hold: each declaration with each entity of its
/// table, from the entity directory.
fn targets_of(schema: &Schema, rows: &RowSpace) -> Result<Vec<Target>, Error> {
    let mut targets = Vec::new();
    let directory = RowKey::cluster_range(Scope::Branch, SystemCluster::Directory.id());
    let mut corrupt = None;
    rows.scan(&directory, |key, row| {
        if let Err(error) = DirectoryRow::decode(row.cell()) {
            corrupt.get_or_insert(error);
        }
        for (decl, _) in schema.derived_for_table(key.entity().table()) {
            targets.push(Target::root(decl, key.entity()));
        }
    })?;
    if let Some(error) = corrupt {
        return Err(error);
    }
    targets.sort_unstable();
    Ok(targets)
}
