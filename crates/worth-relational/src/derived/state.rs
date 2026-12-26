//! One branch head's derived state: a long-lived `worth-signal` graph whose
//! one row source is the head's own paged row tree, with one node per
//! derived output target — a declaration and an entity of its table — and
//! the maps between nodes and targets. Each node produces its target's
//! output row, so a producer reading another output reads its node.
//! Cloning forks it in O(1): the graph, its source tree and both maps are
//! persistent and share every page until one side writes.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use worth_id::{EntityId, Stamp};
use worth_ptree::{Count, HeapNodeStore, PTree};
use worth_signal::{Batch, Graph, NodeId, Reads, SettledRead, Signal, SourceId};

use super::fault::signal;
use super::persist::Deferred;
use crate::indexes::Probes;
use crate::regions::{Lane, RowRegion, RowRegions};
use crate::rows::{
    directory_key, DirectoryRow, RowKey, RowSpace, RowVersion, Scope, SystemCluster,
};
use crate::schema::{
    decl_numbers, row_layout, DerivedReads, ProbeRows, Produced, RowStore, Schema,
};
use crate::Error;

pub(crate) type DerivedGraph = Graph<RowKey, Produced, RowVersion, RowStore, RowRegions>;
pub(super) type GraphReads<'g> = Reads<'g, RowKey, Produced, RowVersion, RowStore, RowRegions>;

/// One output: the index of its declaration and the entity it belongs to.
pub(crate) type Target = (u32, EntityId);

type NodesByTarget = PTree<Target, NodeId, Count, HeapNodeStore>;
/// Each node's target and the output row it produces.
type TargetsByNode = PTree<NodeId, (Target, RowKey, Bound), Count, HeapNodeStore>;
type Bound = Arc<
    dyn Fn(
            &mut GraphReads<'_>,
            Option<(
                &RowSpace,
                &crate::indexes::IndexSet,
                Option<&crate::schema::Emissions>,
            )>,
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
    pub(super) subset: Option<Box<super::subset::Subset>>,
    pub(crate) changed_targets: BTreeSet<Target>,
    /// The stages whose names later producers wait for.
    pub(super) held: super::wave::Hold,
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
            subset: None,
            changed_targets: Default::default(),
            held: Default::default(),
        })
    }

    /// A graph over `rows` with an unsettled node for every target the
    /// rows hold: nothing evaluates until the next settlement, which then
    /// evaluates them all. The reconstructive lane, taken when no settled
    /// state of the head survives.
    pub(crate) fn rebuilt(schema: &Schema, rows: &RowSpace) -> Result<Self, Error> {
        let mut state = Self::fresh(schema, rows)?;
        for target in targets_of(schema, rows)? {
            state.declare(schema, rows, target)?;
        }
        Ok(state)
    }

    /// The index regions `node`'s last evaluation read, in read order.
    pub(crate) fn regions(&self, node: NodeId) -> Result<Vec<Arc<RowRegion>>, Error> {
        let reads = self.graph.recorded_reads(node).map_err(signal)?;
        Ok(reads
            .filter_map(|read| match read {
                SettledRead::Region { region, .. } => Some(region),
                SettledRead::Row { .. } | SettledRead::Range { .. } | SettledRead::Node { .. } => {
                    None
                }
            })
            .collect())
    }

    pub(crate) fn record_settlement(
        &self,
        settled: &worth_signal::SettleReport<Produced>,
        report: &mut super::DerivedReport,
        canonical: bool,
    ) {
        report.evaluated += settled.evaluated();
        report.cut_off += settled.cut_off();
        report.verified += settled.verified();
        report.range_checks += settled.range_checks();
        report.phases += 1;
        if canonical && self.schema.tracing_settlement() {
            for (nodes, equal) in [(settled.changed(), false), (settled.cut_off_nodes(), true)] {
                for &node in nodes {
                    if let Some(target) = self.target_of(node) {
                        self.schema.count(target, |s| {
                            s.executions += 1;
                            s.early_cutoffs += u64::from(equal);
                        });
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
    pub(super) fn witnesses(&self, (decl, subject): Target) -> bool {
        self.schema.settles_witnessed(decl) || self.schema.witnessed(subject.table())
    }

    pub(crate) fn target_of(&self, node: NodeId) -> Option<Target> {
        let Ok(found) = self.targets.get(&node);
        found.map(|found| found.0)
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

    /// Declares the unsettled node computing `target`, the producer of its
    /// output row: `rows` place the target's entity, which must exist.
    pub(crate) fn declare(
        &mut self,
        schema: &Schema,
        rows: &RowSpace,
        target: Target,
    ) -> Result<NodeId, Error> {
        let (decl, entity) = target;
        let declared = schema.numbered(decl)?;
        let placement = rows
            .get(&directory_key(entity))?
            .map(|atom| DirectoryRow::decode(atom.cell()))
            .transpose()?
            .ok_or(Error::UnknownEntity(entity))?;
        let output = super::advance::output_key(schema, rows, declared, placement, entity)?;
        let (producer, source, schema) = (declared.clone(), self.source, schema.clone());
        let (deferred, pages) = (Arc::clone(&self.deferred), rows.pages().clone());
        // Both lanes use the same bound subject. A wave supplies only the
        // accepted roots and receives the probe work. The regions a probe read
        // are recorded with its other reads.
        let bound: Bound = Arc::new(move |reads, roots| {
            let fault = |key| deferred_fault(&deferred, &schema, key);
            let reads = (reads, &pages);
            let reader =
                DerivedReads::new(reads, source, (entity, producer.output), &schema, &fault);
            let mut probes = Probes::default();
            let value = if let Some((rows, indexes, prior)) = roots.filter(|_| producer.indexed > 0)
            {
                let mut probe = |owner, aspect, query, limit, output: ProbeRows<'_>| {
                    let view = (&schema, indexes, rows);
                    let lane = Lane::of(aspect, owner);
                    RowRegion::select(view, lane, query, limit, output, &mut probes)
                };
                reader
                    .with_prior(prior)
                    .with_probe(&mut probe)
                    .evaluate(&producer)?
            } else {
                reader.evaluate(&producer)?
            };
            Ok((value, probes))
        });
        let compute = bound.clone();
        let node = Signal::derive(move |reads: &mut GraphReads<'_>| {
            compute(reads, None).map(|pair| pair.0)
        });
        let node = self
            .graph
            .add(node.produces(source, output, output_row))
            .map_err(signal)?;
        let Ok(nodes) = self.nodes.insert(target, node);
        let Ok(targets) = self.targets.insert(node, (target, output, bound));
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
        let Ok(targets) = self.targets.remove(&node);
        self.targets = targets;
        self.touch(target);
        if self.node_of(target) == Some(node) {
            let Ok(nodes) = self.nodes.remove(&target);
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
    held.get(&(decl, key.entity()))
        .map(|part| part.fault.clone())
}

/// The row an output's producer shows its readers: what its output aspect
/// holds once materialized, or nothing while the producer refuses or
/// produces no row.
fn output_row(produced: &Produced, stamp: Stamp) -> Option<RowVersion> {
    let cell = produced.as_ref().ok()?.0.cell()?.clone();
    Some(RowVersion::Cell { stamp, cell })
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
