//! Each accepted wave releases its materialized keys before later readers
//! run. A blocked projection or writer may need a later scalar. Index
//! reductions wait for all writers, including newly emitted subjects.
use std::collections::BTreeMap;

use worth_exec::Work;
use worth_signal::NodeId;

use super::rehearsal::Parts;
use super::state::GraphReads;
use super::{signal, Attempt, DerivedReport, DerivedState};
use crate::indexes::{IndexSet, Probes};
use crate::rows::{RowSpace, NO_ITEM, PRESENCE};
use crate::schema::{
    Author, Disclosers, Fault, Parents, Produced, ProducerDefect, ProducerFailure, Schema,
};
use crate::{Error, Stop};

mod dag;
pub(crate) use dag::{Dag, Discoveries, FootprintIndex, FootprintWire, Item, Projections};
mod order;
pub(crate) use order::order_in_target;

pub(crate) type Visible<'a> = dyn Fn(worth_id::EntityId) -> Result<bool, Error> + 'a;

/// Only a completed callback contributes work. A replay still settles its
/// node, including equality decisions and child notifications.
pub(crate) struct WaveWork {
    pub(crate) probes: Option<Probes>,
    cost: Option<worth_exec::CostRecord>,
}

pub(crate) type OrderKey = (usize, u64, u16, u16);
impl DerivedState {
    pub(crate) fn settle_bucket(
        &mut self,
        nodes: &[NodeId],
        roots: (&RowSpace, &IndexSet),
        work: &Work,
        report: &mut DerivedReport,
        attempt: &mut Attempt,
        (parents, parts): (&Parents<'_>, &Parts),
    ) -> Result<(Vec<NodeId>, worth_signal::SettleReport<Produced>), Error> {
        report.settlement_waves += 1;
        // Internal rank postings and managed index projections have no user callback.
        let callbacks = nodes
            .iter()
            .filter_map(|&n| self.target_of(n))
            .filter_map(|t| self.schema.numbered(t.0).ok())
            .filter(|d| d.fixed.is_none() && d.rank_input().is_none())
            .count();
        report.max_in_flight = report
            .max_in_flight
            .max(callbacks.min(work.policy().max_workers().get()));
        let compute = self.computations(nodes, Some(roots), Some(parents), parts)?;
        let halted = attempt.halted();
        let wave = self.graph.settle_wave(nodes, work, |node, reads| {
            let answer = compute(node, reads);
            halted.note(node, reads);
            answer
        });
        let (settled, records) = match wave.map_err(signal) {
            Ok(settled) => settled,
            Err(error) => {
                if let Some(Stop::Execution(_)) = error.interruption() {
                    attempt.stopped(self, nodes, halted);
                }
                return Err(error);
            }
        };
        let accepted = self.finish_bucket(nodes, &settled, records, report, attempt)?;
        Ok((accepted, settled))
    }

    pub(crate) fn computations<'a>(
        &self,
        nodes: &[NodeId],
        roots: Option<(&'a RowSpace, &'a IndexSet)>,
        parents: Option<&'a Parents<'a>>,
        parts: &'a Parts,
    ) -> Result<
        impl Fn(NodeId, &mut GraphReads<'_>) -> Result<(Produced, WaveWork), worth_signal::Pending>
            + Sync
            + use<'a>,
        Error,
    > {
        let mut ready = BTreeMap::new();
        for &node in nodes {
            // Offer retained answers before dispatch. A new caller can lead
            // the wave without racing the previous holder to the flight.
            if let Some(parents) = parents
                && let Some(Ok((_, rows))) = self.graph.peek(node).map_err(signal)?
                && !rows.shared.is_empty()
            {
                parents.shared.offer(rows);
            }
            ready.insert(node, self.bound(node)?);
        }
        let replayed = self.replaying(parts);
        let record = self.costs.is_some();
        let evaluate = move |node, reads: &mut GraphReads<'_>| {
            if let Some(value) = replayed(node, reads, parents) {
                return Ok((value, None));
            }
            let Some(compute) = ready.get(&node) else {
                // Only a wave's own nodes are evaluated.
                let author = Author {
                    subject: NO_ITEM,
                    output: PRESENCE,
                };
                let fault = Fault::Defect(ProducerDefect::Undeclared);
                let failure = ProducerFailure {
                    author,
                    disclosers: Disclosers::default(),
                    fault,
                };
                return Ok((Err(failure), None));
            };
            let (value, probes) = match parents {
                Some(parents) => parents.run(node, |parent| compute(reads, roots, Some(parent))),
                None => compute(reads, roots, None),
            }?;
            Ok((value, Some(probes)))
        };
        Ok(move |node, reads: &mut GraphReads<'_>| {
            let (result, cost) = if record {
                reads.record_cost(|reads| evaluate(node, reads))
            } else {
                (evaluate(node, reads), None)
            };
            let (value, probes) = result?;
            Ok((value, WaveWork { probes, cost }))
        })
    }

    pub(crate) fn finish_bucket(
        &mut self,
        nodes: &[NodeId],
        settled: &worth_signal::SettleReport<Produced>,
        records: Vec<(NodeId, WaveWork)>,
        report: &mut DerivedReport,
        attempt: &mut Attempt,
    ) -> Result<Vec<NodeId>, Error> {
        report.phases = report.phases.max(1);
        self.record_settlement(settled, report, attempt, &records);
        if self.costs.is_some() {
            for (node, record) in records {
                if let Some(target) = self.target_of(node)
                    && let Some(costs) = &mut self.costs
                {
                    costs.insert(target, record.cost);
                }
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
