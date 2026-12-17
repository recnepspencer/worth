//! Each accepted wave releases its materialized keys before later readers
//! run. A blocked projection or writer may need a later scalar. Index
//! reductions wait for all writers, including newly emitted subjects.
use super::state::GraphReads;
use super::{signal, DerivedReport, DerivedState, Target};
use crate::indexes::{rank_of, IndexSet, Watch};
use crate::rows::RowSpace;
use crate::schema::{DerivedDecl, Order, Produced, ProducerFailure, Schema};
use crate::Error;
use std::collections::BTreeMap;
use worth_exec::Work;
use worth_id::SchemaAspectId;
use worth_signal::NodeId;

mod dag;
pub(crate) use dag::{Dag, FootprintIndex, FootprintWire, Item, Projections};
mod hold;
pub(crate) use hold::StageKey;
mod proposal;
pub(crate) use proposal::Proposal;

pub(crate) type Visible<'a> = dyn Fn(worth_id::EntityId) -> Result<bool, Error> + 'a;
pub(crate) enum Dispatch<'a> {
    View,
    Commit,
    Preview(&'a Visible<'a>),
}

pub(crate) type OrderKey = (u8, u64, u16);
type Buckets<'a> = BTreeMap<OrderKey, Vec<(NodeId, worth_id::EntityId, &'a DerivedDecl)>>;

pub(crate) struct Bucket {
    pub(crate) order: OrderKey,
    pub(crate) nodes: Vec<NodeId>,
    pub(crate) deferred: bool,
}

/// Only an actual predicate wake defers a reader. A moved posting may
/// still need its writer, or the first hit may precede another insertion
/// into the same partition. Keep the widest affected prefix per output.
#[derive(Clone, Default)]
pub(crate) struct WakeCauses {
    writers: BTreeMap<Target, BTreeMap<SchemaAspectId, u64>>,
}

impl WakeCauses {
    pub(super) fn note(
        &mut self,
        reader: Target,
        watch: &Watch,
        emitter: Option<SchemaAspectId>,
        sources: &[SchemaAspectId],
    ) {
        let writers = self.writers.entry(reader).or_default();
        for output in emitter
            .into_iter()
            .chain([watch.aspect])
            .chain(sources.iter().copied())
        {
            let limit = writers.entry(output).or_default();
            *limit = (*limit).max(watch.limit);
        }
    }
}

pub(crate) enum Stage {
    Settled(Vec<NodeId>),
    Ranked(Vec<Bucket>),
    Dag(Vec<NodeId>),
    Withheld,
}

impl Stage {
    /// Whether no producer could run.
    pub(crate) fn idle(&self) -> bool {
        match self {
            Stage::Withheld => true,
            Stage::Settled(nodes) | Stage::Dag(nodes) => nodes.is_empty(),
            Stage::Ranked(window) => window.is_empty(),
        }
    }
}

impl DerivedState {
    fn buckets<'a>(&self, schema: &'a Schema, rows: &RowSpace) -> Result<Buckets<'a>, Error> {
        let mut buckets = BTreeMap::<_, Vec<_>>::new();
        for node in self.unsettled() {
            let target = self
                .target_of(node)
                .ok_or(Error::Corrupt("missing producer target"))?;
            let decl = schema.numbered(target.0)?;
            if self.holds_blocked(decl) {
                continue;
            }
            let order = match decl.order {
                Order::Ranked { stage, .. } => (1, rank_of(schema, rows, target.1)?, stage),
                Order::Index(_) => (0, 0, 0),
                Order::Unranked if decl.fixed.is_some() => (0, 0, 0),
                Order::Unranked => match decl.terminal {
                    Some(stage) => (2, u64::from(stage), 0),
                    None if !decl.emits.is_empty() => (3, 0, 0),
                    None => (4, 0, 0),
                },
            };
            buckets
                .entry(order)
                .or_default()
                .push((node, target.1, decl));
        }
        Ok(buckets)
    }

    /// Rebuild membership after every publication. The canonical frontier
    /// includes projections and new siblings even while attempts are cached.
    pub(crate) fn settle_stage(
        &mut self,
        schema: &Schema,
        roots: (&RowSpace, &IndexSet),
        work: &Work,
        report: &mut DerivedReport,
        (first_blocked, causes): (bool, Option<&WakeCauses>),
        dispatch: Dispatch<'_>,
    ) -> Result<Stage, Error> {
        let mut buckets = self.buckets(schema, roots.0)?;
        if schema.has_footprints() && !matches!(dispatch, Dispatch::View) {
            let mut ranked = Vec::new();
            let mut declared = false;
            for (key, entries) in &mut buckets {
                if key.0 > 1 {
                    break;
                }
                if let Dispatch::Preview(sees) = dispatch {
                    let mut visible = Vec::new();
                    for (node, id, decl) in std::mem::take(entries) {
                        let root = self.preview_root(schema, roots.0, node, id)?;
                        if sees(root)? {
                            visible.push((node, id, decl))
                        }
                    }
                    *entries = visible;
                }
                for &(node, _, decl) in entries.iter() {
                    declared |= matches!(decl.order, Order::Ranked { .. });
                    ranked.push(node);
                }
            }
            if declared {
                return Ok(Stage::Dag(ranked));
            }
            buckets.retain(|_, v| !v.is_empty());
            if matches!(dispatch, Dispatch::Preview(_))
                && buckets.is_empty()
                && self.has_unsettled()
            {
                return Ok(Stage::Withheld);
            }
        }
        let width = work.policy().max_workers().get().min(16);
        if let Some(causes) = causes
            && width > 1
            && !first_blocked
            && buckets.keys().next().is_some_and(|key| key.0 == 1)
        {
            return Ok(Stage::Ranked(self.window(&buckets, causes, width)));
        }
        self.settle_first(buckets, roots, work, report, first_blocked)
            .map(Stage::Settled)
    }

    fn window(&self, buckets: &Buckets<'_>, causes: &WakeCauses, width: usize) -> Vec<Bucket> {
        let mut earlier = BTreeMap::new();
        let mut window = Vec::new();
        for (&order, nodes) in buckets.iter().take_while(|(key, _)| key.0 == 1) {
            if window.len() == width {
                break;
            }
            let mut deferred = false;
            if !causes.writers.is_empty() {
                // Ranked subjects share their disclosure owner's cluster.
                deferred = nodes.iter().any(|&(node, _, _)| {
                    let Some(target) = self.target_of(node) else {
                        return false;
                    };
                    let Some(writers) = causes.writers.get(&target) else {
                        return false;
                    };
                    self.output_of(node).is_some_and(|key| {
                        writers.iter().any(|(&output, limit)| {
                            earlier
                                .get(&(key.cluster(), output))
                                .is_some_and(|rank| rank <= limit)
                        })
                    })
                });
                for &(node, _, decl) in nodes {
                    if let Some(key) = self.output_of(node) {
                        earlier
                            .entry((key.cluster(), decl.output()))
                            .or_insert(order.1);
                    }
                }
            }
            if window.last().is_some_and(|b: &Bucket| b.order.1 == order.1) {
                continue;
            }
            window.push(Bucket {
                order,
                nodes: nodes.iter().map(|entry| entry.0).collect(),
                deferred,
            });
        }
        window
    }

    /// A private chain can cross the projections its own emissions woke,
    /// but can neither run another rank nor skip a known pending writer.
    pub(crate) fn next_private(
        &self,
        schema: &Schema,
        rows: &RowSpace,
        rank: u64,
        causes: &WakeCauses,
        base: &DerivedState,
    ) -> Result<Option<Bucket>, Error> {
        let buckets = self.buckets(schema, rows)?;
        if let Some((&order @ (0, _, _), nodes)) = buckets.first_key_value() {
            return Ok(Some(Bucket {
                order,
                nodes: nodes.iter().map(|entry| entry.0).collect(),
                deferred: false,
            }));
        }
        let Some(next) = self
            .window(&buckets, causes, usize::MAX)
            .into_iter()
            .find(|b| b.order.1 == rank && !b.deferred)
        else {
            return Ok(None);
        };
        // A cold reader has no subscriptions yet. When advancing past its
        // own writer, don't run it ahead of lower ranks still constructing
        // the same earlier-stage index in its disclosure partition.
        if let Some(readers) = buckets.get(&next.order) {
            for &(node, _, reader) in readers {
                if reader.indexed <= 1 || !matches!(base.graph.is_current(node), Ok(false)) {
                    continue;
                }
                let cluster = self.output_of(node).map(|key| key.cluster());
                for (&(_, _, stage), pending) in buckets.range(..(1, rank, 0)) {
                    if stage < next.order.2
                        && pending.iter().any(|&(id, _, writer)| {
                            self.output_of(id).map(|key| key.cluster()) == cluster
                                && schema.indexes().iter().any(|index| {
                                    schema.aspect(index.aspect()).is_ok_and(|aspect| {
                                        writer.emits.contains(&aspect.table())
                                            || writer.output() == aspect.id()
                                            || aspect.index_sources().contains(&writer.output())
                                    })
                                })
                        })
                    {
                        return Ok(None);
                    }
                }
            }
        }
        Ok(Some(next))
    }

    fn settle_first(
        &mut self,
        buckets: Buckets<'_>,
        roots: (&RowSpace, &IndexSet),
        work: &Work,
        report: &mut DerivedReport,
        first_blocked: bool,
    ) -> Result<Vec<NodeId>, Error> {
        let mut cycle = None;
        let mut ordered = false;
        for ((tier, _, _), bucket) in buckets {
            // Never pass an unsettled rank or stage to run a later writer.
            if ordered && tier <= 3 {
                continue;
            }
            ordered |= matches!(tier, 1 | 2);
            // Only scalar dependencies may run ahead of pending writers.
            let blocked = cycle.is_some();
            let mut nodes = Vec::new();
            for (node, entity, decl) in bucket {
                if tier == 4 && (decl.indexed > 1 && blocked || !blocked && self.holds(decl)) {
                    continue;
                }
                nodes.push(node);
                let output = decl.output();
                cycle.get_or_insert(Error::DerivedCycle { entity, output });
            }
            if !nodes.is_empty() && !(first_blocked && tier == 1) {
                let accepted = self.settle_bucket(nodes, roots, work, report)?;
                if !accepted.is_empty() {
                    return Ok(accepted);
                }
            }
        }
        cycle.map_or_else(|| Ok(Vec::new()), Err)
    }

    pub(crate) fn settle_bucket(
        &mut self,
        nodes: Vec<NodeId>,
        roots: (&RowSpace, &IndexSet),
        work: &Work,
        report: &mut DerivedReport,
    ) -> Result<Vec<NodeId>, Error> {
        report.settlement_waves += 1;
        report.max_in_flight = report.max_in_flight.max(1);
        let compute = self.computations(&nodes, roots)?;
        let (settled, records) = self
            .graph
            .settle_wave(&nodes, work, compute)
            .map_err(signal)?;
        self.finish_bucket(&nodes, settled, records, report)
    }

    fn computations<'a>(
        &self,
        nodes: &[NodeId],
        roots: (&'a RowSpace, &'a IndexSet),
    ) -> Result<
        impl Fn(NodeId, &mut GraphReads<'_>) -> Result<(Produced, Vec<Watch>), worth_signal::Pending>
            + Sync
            + use<'a>,
        Error,
    > {
        let mut ready = BTreeMap::new();
        for &node in nodes {
            ready.insert(node, self.bound(node)?);
        }
        Ok(
            move |node: NodeId, reads: &mut GraphReads<'_>| match ready.get(&node) {
                Some(compute) => compute(reads, Some(roots)),
                None => Ok((
                    Err(ProducerFailure::Refused("unknown wave target".into())),
                    Vec::new(),
                )),
            },
        )
    }

    fn finish_bucket(
        &mut self,
        nodes: &[NodeId],
        settled: worth_signal::SettleReport<Produced>,
        records: impl IntoIterator<Item = (NodeId, Vec<Watch>)>,
        report: &mut DerivedReport,
    ) -> Result<Vec<NodeId>, Error> {
        report.evaluated += settled.evaluated();
        report.cut_off += settled.cut_off();
        report.verified += settled.verified();
        report.range_checks += settled.range_checks();
        report.phases += 1;
        for (node, watches) in records {
            if let Some(target) = self.target_of(node) {
                self.subscriptions.replace(target, watches);
            }
        }
        let mut accepted = Vec::new();
        for &node in nodes {
            if self.graph.is_current(node).map_err(signal)? {
                accepted.push(node);
            }
        }
        Ok(accepted)
    }
}
