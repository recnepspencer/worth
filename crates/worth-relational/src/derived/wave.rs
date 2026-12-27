//! Each accepted wave releases its materialized keys before later readers
//! run. A blocked projection or writer may need a later scalar. Index
//! reductions wait for all writers, including newly emitted subjects.
use super::state::GraphReads;
use super::{signal, DerivedReport, DerivedState, Target};
use crate::indexes::{IndexSet, Probes};
use crate::rows::RowSpace;
use crate::schema::{DerivedDecl, Order, Produced, ProducerFailure, Schema};
use crate::Error;
use std::collections::{BTreeMap, BTreeSet};
use worth_exec::Work;
use worth_id::SchemaAspectId;
use worth_signal::NodeId;

mod dag;
pub(crate) use dag::{Dag, Discoveries, FootprintIndex, FootprintWire, Item, Projections};
mod hold;
pub(crate) use hold::{order_of, Hold};
mod proposal;
pub(crate) use proposal::{Outside, Proposal};

pub(crate) type Visible<'a> = dyn Fn(worth_id::EntityId) -> Result<bool, Error> + 'a;
pub(crate) enum Dispatch<'a> {
    View,
    Commit,
    Preview(Option<&'a Visible<'a>>),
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
        limit: u64,
        outputs: impl Iterator<Item = SchemaAspectId>,
    ) {
        let writers = self.writers.entry(reader).or_default();
        for output in outputs {
            let widest = writers.entry(output).or_default();
            *widest = (*widest).max(limit);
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
    fn buckets<'a>(
        &self,
        schema: &'a Schema,
        rows: &RowSpace,
        sees: Option<&Visible<'_>>,
    ) -> Result<Buckets<'a>, Error> {
        let mut buckets = BTreeMap::<_, Vec<_>>::new();
        let settling: Vec<_> = (self.settling(schema, rows, sees)).collect::<Result<_, _>>()?;
        let unsettled: BTreeSet<_> = settling.iter().map(|(_, _, d)| d.output()).collect();
        for (node, id, decl) in settling {
            // Its inputs' writers are among these, so something else runs.
            if !decl.awaits().is_disjoint(&unsettled) {
                continue;
            }
            let order = hold::order_in(schema, rows, decl, id)?;
            if !self.holds_blocked(order) {
                buckets.entry(order).or_default().push((node, id, decl));
            }
        }
        if schema.has_rank_parents() {
            for ((tier, _, _), bucket) in &mut buckets {
                if *tier == 1 {
                    bucket.sort_unstable_by_key(|(_, id, d)| (*id, d.output()));
                }
            }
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
        let preview = match dispatch {
            Dispatch::Preview(sees) => sees,
            Dispatch::Commit | Dispatch::View => None,
        };
        let buckets = self.buckets(schema, roots.0, preview)?;
        if schema.has_footprints() && !matches!(dispatch, Dispatch::View) {
            let mut ranked = Vec::new();
            let mut declared = false;
            for (key, entries) in &buckets {
                if key.0 > 1 {
                    break;
                }
                for &(node, _, decl) in entries.iter() {
                    declared |= matches!(decl.order, Order::Ranked { .. });
                    ranked.push(node);
                }
            }
            if declared {
                return Ok(Stage::Dag(ranked));
            }
        }
        if preview.is_some() && buckets.is_empty() && self.has_unsettled() {
            return Ok(Stage::Withheld);
        }
        let width = work.policy().max_workers().get().min(16);
        if let Some(causes) = causes
            && width > 1
            && !first_blocked
            && buckets.keys().next().is_some_and(|key| key.0 == 1)
        {
            return Ok(Stage::Ranked(self.window(&buckets, causes, width)));
        }
        self.settle_first(
            buckets,
            roots,
            work,
            report,
            first_blocked,
            matches!(dispatch, Dispatch::Commit),
        )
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
        let buckets = self.buckets(schema, rows, None)?;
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
        // A cold reader has recorded no region yet. When advancing past its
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
        canonical: bool,
    ) -> Result<Vec<NodeId>, Error> {
        let mut cycle = None;
        let mut ordered = false;
        for (key @ (tier, _, _), bucket) in buckets {
            // Never pass an unsettled rank or stage to run a later writer.
            let scalar = hold::is_scalar(tier);
            if ordered && !scalar {
                continue;
            }
            ordered |= matches!(tier, 1 | 2);
            // Only scalar dependencies may run ahead of pending writers.
            let blocked = cycle.is_some();
            let mut nodes = Vec::new();
            for (node, entity, decl) in bucket {
                if scalar && (decl.indexed > 1 && blocked || !blocked && self.holds(key)) {
                    continue;
                }
                nodes.push(node);
                let output = decl.output();
                cycle.get_or_insert(Error::DerivedCycle { entity, output });
            }
            if first_blocked && tier == 1 {
                continue;
            }
            // A receipt counts the writer's own outputs in waves of their
            // own, so that it cannot tell of a row settled from a hidden one.
            let (witnessed, own): (Vec<_>, Vec<_>) = (nodes.into_iter())
                .partition(|&node| self.target_of(node).is_some_and(|t| self.witnesses(t)));
            let mut uncounted = DerivedReport::default();
            for (nodes, report) in [(own, &mut *report), (witnessed, &mut uncounted)] {
                if nodes.is_empty() {
                    continue;
                }
                let (accepted, _) = self.settle_bucket(&nodes, roots, work, report, canonical)?;
                if !accepted.is_empty() {
                    return Ok(accepted);
                }
            }
        }
        cycle.map_or_else(|| Ok(Vec::new()), Err)
    }

    pub(crate) fn settle_bucket(
        &mut self,
        nodes: &[NodeId],
        roots: (&RowSpace, &IndexSet),
        work: &Work,
        report: &mut DerivedReport,
        canonical: bool,
    ) -> Result<(Vec<NodeId>, Vec<(NodeId, NodeId)>), Error> {
        report.settlement_waves += 1;
        report.max_in_flight = report.max_in_flight.max(1);
        let compute = self.computations(nodes, roots)?;
        let (settled, records) = self
            .graph
            .settle_wave(nodes, work, compute)
            .map_err(signal)?;
        let waits = settled.waits().to_vec();
        let accepted = self.finish_bucket(nodes, settled, records, report, canonical)?;
        Ok((accepted, waits))
    }

    fn computations<'a>(
        &self,
        nodes: &[NodeId],
        roots: (&'a RowSpace, &'a IndexSet),
    ) -> Result<
        impl Fn(NodeId, &mut GraphReads<'_>) -> Result<(Produced, Probes), worth_signal::Pending>
            + Sync
            + use<'a>,
        Error,
    > {
        let mut ready = BTreeMap::new();
        for &node in nodes {
            let prior = self
                .graph
                .peek(node)
                .map_err(signal)?
                .and_then(|p| p.as_ref().ok())
                .filter(|(_, rows)| !rows.decisions.is_empty())
                .map(|(_, rows)| rows.clone());
            ready.insert(node, (self.bound(node)?, prior));
        }
        Ok(move |node, reads: &mut GraphReads<'_>| {
            let Some((compute, prior)) = ready.get(&node) else {
                let fault = ProducerFailure::Refused("unknown wave target".into());
                return Ok((Err(fault), Probes::default()));
            };
            compute(reads, Some((roots.0, roots.1, prior.as_ref())))
        })
    }

    fn finish_bucket(
        &mut self,
        nodes: &[NodeId],
        settled: worth_signal::SettleReport<Produced>,
        records: impl IntoIterator<Item = (NodeId, Probes)>,
        report: &mut DerivedReport,
        canonical: bool,
    ) -> Result<Vec<NodeId>, Error> {
        self.record_settlement(&settled, report, canonical);
        for (node, probes) in records {
            if canonical
                && probes.candidates != 0
                && let Some(target) = self.target_of(node)
            {
                self.schema.count(target, |s| {
                    s.probe_candidates += probes.candidates;
                    s.probe_hits += probes.hits;
                });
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
