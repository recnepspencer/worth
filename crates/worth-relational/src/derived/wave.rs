//! Each accepted wave releases its materialized keys before later readers
//! run. A blocked projection or writer may need a later scalar. Index
//! reductions wait for all writers, including newly emitted subjects.
use std::collections::{BTreeMap, BTreeSet};

use worth_exec::Work;
use worth_signal::NodeId;

use super::rehearsal::Parts;
use super::state::GraphReads;
use super::{signal, DerivedReport, DerivedState};
use crate::indexes::{IndexSet, Probes};
use crate::rows::RowSpace;
use crate::schema::{DerivedDecl, Parents, Produced, ProducerFailure, Schema};
use crate::Error;

mod dag;
pub(crate) use dag::{Dag, Discoveries, FootprintIndex, FootprintWire, Item, Projections};
mod hold;
pub(crate) use hold::{is_scalar, order_in_target, order_of, Hold};

pub(crate) type Visible<'a> = dyn Fn(worth_id::EntityId) -> Result<bool, Error> + 'a;

pub(crate) enum Dispatch<'a> {
    Commit,
    Preview(Option<&'a Visible<'a>>),
}

pub(crate) type OrderKey = (u8, u64, u16);
type Buckets<'a> = BTreeMap<OrderKey, Vec<(NodeId, worth_id::EntityId, &'a DerivedDecl)>>;

impl DerivedState {
    fn view_buckets<'a>(&self, schema: &'a Schema, rows: &RowSpace) -> Result<Buckets<'a>, Error> {
        let mut buckets = BTreeMap::<_, Vec<_>>::new();
        let settling: Vec<_> = self
            .settling(schema, rows, None)
            .collect::<Result<_, _>>()?;
        let unsettled: BTreeSet<_> = settling.iter().map(|(_, _, d)| d.output()).collect();
        for (node, id, decl) in settling {
            if !decl.awaits().is_disjoint(&unsettled) {
                continue;
            }
            let target = self
                .target_of(node)
                .ok_or(Error::Corrupt("missing producer target"))?;
            let order = hold::order_in_target(schema, rows, decl, target)?;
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

    /// Settle one stage of a private read-view causal graph (serial, never
    /// publishing changes).
    pub(crate) fn settle_view_stage(
        &mut self,
        schema: &Schema,
        roots: (&RowSpace, &IndexSet),
        work: &Work,
    ) -> Result<Vec<NodeId>, Error> {
        let buckets = self.view_buckets(schema, roots.0)?;
        let mut cycle = None;
        let mut ordered = false;
        let mut report = DerivedReport::default();
        for (key @ (tier, _, _), bucket) in buckets {
            let scalar = hold::is_scalar(tier);
            if ordered && !scalar {
                continue;
            }
            ordered |= matches!(tier, 1 | 2);
            let blocked = cycle.is_some();
            let mut nodes = Vec::new();
            for (node, entity, decl) in bucket {
                if scalar && (decl.indexed > 1 && blocked || !blocked && self.holds(key)) {
                    continue;
                }
                nodes.push(node);
                cycle.get_or_insert(Error::DerivedCycle {
                    entity,
                    output: decl.output(),
                });
            }
            if nodes.is_empty() {
                continue;
            }
            let (accepted, _) = self.settle_bucket(
                &nodes,
                roots,
                work,
                &mut report,
                false,
                Some(&Parents::new(roots.0, None)),
            )?;
            if !accepted.is_empty() {
                return Ok(accepted);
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
        parents: Option<&Parents<'_>>,
    ) -> Result<(Vec<NodeId>, Vec<(NodeId, NodeId)>), Error> {
        report.settlement_waves += 1;
        report.max_in_flight = report.max_in_flight.max(1);
        let parts = self.rehearsed(nodes, roots.0)?;
        let compute = self.computations(nodes, Some(roots), parents, &parts)?;
        let (settled, records) = self
            .graph
            .settle_wave(nodes, work, compute)
            .map_err(signal)?;
        let waits = settled.waits().to_vec();
        let accepted = self.finish_bucket(nodes, settled, records, report, canonical)?;
        Ok((accepted, waits))
    }

    pub(crate) fn computations<'a>(
        &self,
        nodes: &[NodeId],
        roots: Option<(&'a RowSpace, &'a IndexSet)>,
        parents: Option<&'a Parents<'a>>,
        parts: &'a Parts,
    ) -> Result<
        impl Fn(NodeId, &mut GraphReads<'_>) -> Result<(Produced, Probes), worth_signal::Pending>
            + Sync
            + use<'a>,
        Error,
    > {
        let mut ready = BTreeMap::new();
        for &node in nodes {
            ready.insert(node, self.bound(node)?);
        }
        let replayed = self.replaying(parts);
        Ok(move |node, reads: &mut GraphReads<'_>| {
            if let Some(value) = replayed(node, reads, parents) {
                return Ok((value, Probes::default()));
            }
            let Some(compute) = ready.get(&node) else {
                let fault = ProducerFailure::Refused("unknown wave target".into());
                return Ok((Err(fault), Probes::default()));
            };
            match parents {
                Some(parents) => parents.run(node, |parent| compute(reads, roots, Some(parent))),
                None => compute(reads, roots, None),
            }
        })
    }

    pub(crate) fn finish_bucket(
        &mut self,
        nodes: &[NodeId],
        settled: worth_signal::SettleReport<Produced>,
        records: impl IntoIterator<Item = (NodeId, Probes)>,
        report: &mut DerivedReport,
        canonical: bool,
    ) -> Result<Vec<NodeId>, Error> {
        report.phases += 1;
        self.record_settlement(&settled, report, canonical);
        for (node, probes) in records {
            if canonical
                && probes.candidates != 0
                && let Some(target) = self.target_of(node)
            {
                self.schema.count((target.0, target.1), |s| {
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
