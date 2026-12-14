//! Each accepted wave releases its materialized keys before later readers
//! run. A blocked projection or writer may need a later scalar. Index
//! reductions wait for all writers, including newly emitted subjects.
use super::state::GraphReads;
use super::{signal, DerivedReport, DerivedState, Target};
use crate::indexes::{rank_of, IndexSet, Watch};
use crate::rows::{RowChange, RowKey, RowSpace, RowVersion};
use crate::schema::{DerivedDecl, Order, Produced, ProducerFailure, RowStore, Schema};
use crate::Error;
use std::collections::BTreeMap;
use worth_exec::Work;
use worth_id::SchemaAspectId;
use worth_signal::NodeId;

type OrderKey = (u8, u64, u16);
type Buckets<'a> = BTreeMap<OrderKey, Vec<(NodeId, worth_id::EntityId, &'a DerivedDecl)>>;

pub(crate) struct Bucket {
    order: OrderKey,
    nodes: Vec<NodeId>,
    pub(crate) deferred: bool,
}

/// Only an actual predicate wake defers a reader. A moved posting may
/// still need its writer, or the first hit may precede another insertion
/// into the same partition. Keep the widest affected prefix per output.
#[derive(Default)]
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

pub(crate) enum Frontier {
    Settled(Vec<NodeId>),
    Ready,
    Rescan,
}

pub(crate) enum Stage {
    Settled(Vec<NodeId>),
    Ranked(Vec<Bucket>),
}

type Proposal =
    worth_signal::EvaluatedWave<RowKey, Produced, RowVersion, RowStore, (Vec<Watch>, bool)>;

impl DerivedState {
    fn buckets<'a>(&self, schema: &'a Schema, rows: &RowSpace) -> Result<Buckets<'a>, Error> {
        let mut buckets = BTreeMap::<_, Vec<_>>::new();
        for node in self.unsettled() {
            let target = self
                .target_of(node)
                .ok_or(Error::Corrupt("missing producer target"))?;
            let decl = schema.numbered(target.0)?;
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

    /// Recheck the entire first bucket, not just the original members.
    /// An emission can insert a projection, an earlier stage or a sibling.
    pub(crate) fn frontier(
        &mut self,
        schema: &Schema,
        roots: (&RowSpace, &IndexSet),
        next: &Bucket,
        work: &Work,
        report: &mut DerivedReport,
    ) -> Result<Frontier, Error> {
        let buckets = self.buckets(schema, roots.0)?;
        Ok(match buckets.first_key_value() {
            Some(((0, _, _), _)) => {
                Frontier::Settled(self.settle_first(buckets, roots, work, report, false)?)
            }
            Some((key, nodes))
                if key == &next.order
                    && nodes
                        .iter()
                        .map(|entry| entry.0)
                        .eq(next.nodes.iter().copied()) =>
            {
                Frontier::Ready
            }
            _ => Frontier::Rescan,
        })
    }

    pub(crate) fn settle_stage(
        &mut self,
        schema: &Schema,
        roots: (&RowSpace, &IndexSet),
        work: &Work,
        report: &mut DerivedReport,
        first_blocked: bool,
        causes: Option<&WakeCauses>,
    ) -> Result<Stage, Error> {
        let buckets = self.buckets(schema, roots.0)?;
        // Bound both speculative output retention and the number of prior
        // phases whose predicates each attempt must check.
        let width = work.policy().max_workers().get().min(16);
        if let Some(causes) = causes
            && width > 1
            && !first_blocked
            && buckets.keys().take(2).filter(|key| key.0 == 1).count() == 2
        {
            let window = self.window(&buckets, causes, width);
            if window.len() > 1 {
                return Ok(Stage::Ranked(window));
            }
        }
        self.settle_first(buckets, roots, work, report, first_blocked)
            .map(Stage::Settled)
    }

    fn window(&self, buckets: &Buckets<'_>, causes: &WakeCauses, width: usize) -> Vec<Bucket> {
        let mut earlier = BTreeMap::new();
        let mut window = Vec::new();
        for (&order, nodes) in buckets.iter().take(width).take_while(|(key, _)| key.0 == 1) {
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
            window.push(Bucket {
                order,
                nodes: nodes.iter().map(|entry| entry.0).collect(),
                deferred,
            });
        }
        // Interior holes retain their serial place. A trailing dependency
        // can join the next window once its writer has settled.
        while window.last().is_some_and(|b| b.deferred) {
            window.pop();
        }
        window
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
                if tier == 4 && decl.indexed > 1 && blocked {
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

    fn settle_bucket(
        &mut self,
        nodes: Vec<NodeId>,
        roots: (&RowSpace, &IndexSet),
        work: &Work,
        report: &mut DerivedReport,
    ) -> Result<Vec<NodeId>, Error> {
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

    pub(crate) fn propose(
        &self,
        bucket: &Bucket,
        roots: (&RowSpace, &IndexSet),
        work: &Work,
    ) -> Result<Proposal, Error> {
        let compute = self.computations(&bucket.nodes, roots)?;
        self.graph
            .evaluate_wave(&bucket.nodes, work, |node, reads| {
                let (value, watches) = compute(node, reads)?;
                let success = value.is_ok();
                Ok((value, (watches, success)))
            })
            .map_err(signal)
    }

    pub(crate) fn reusable<'a>(
        &self,
        proposal: &Proposal,
        schema: &Schema,
        writes: impl Iterator<Item = Option<(&'a RowSpace, &'a RowSpace, &'a [RowChange])>>,
    ) -> bool {
        if !self.graph.wave_holds(proposal) {
            return false;
        }
        let mut reads = super::subscriptions::Subscriptions::default();
        for (node, (watches, success)) in proposal.records() {
            if !success {
                return false;
            }
            let Some(target) = self.target_of(node) else {
                return false;
            };
            reads.replace(target, watches.clone());
        }
        // Use the live invalidator, including both images of each move.
        // Never coalesce intervening phases to just their net change.
        for phase in writes {
            let Some((before, after, changes)) = phase else {
                return false;
            };
            if !reads
                .affected(
                    schema,
                    (before, after),
                    &changes.iter().collect::<Vec<_>>(),
                    None,
                )
                .is_ok_and(|wake| wake.is_empty())
            {
                return false;
            }
        }
        true
    }

    pub(crate) fn accept(
        &mut self,
        bucket: &Bucket,
        proposal: Proposal,
        report: &mut DerivedReport,
    ) -> Result<Vec<NodeId>, Error> {
        let (settled, records) = self.graph.accept_wave(proposal).map_err(signal)?;
        self.finish_bucket(
            &bucket.nodes,
            settled,
            records.into_iter().map(|(node, (reads, _))| (node, reads)),
            report,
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
