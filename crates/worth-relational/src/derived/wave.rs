//! Each accepted wave releases its materialized keys before later readers
//! run. A blocked projection or writer may need a later scalar. Index
//! reductions wait for all writers, including newly emitted subjects.
use std::collections::BTreeMap;

use worth_exec::Work;
use worth_signal::NodeId;

use super::rehearsal::Parts;
use super::state::GraphReads;
use super::{signal, DerivedReport, DerivedState};
use crate::indexes::{IndexSet, Probes};
use crate::rows::RowSpace;
use crate::schema::{Parents, Produced, ProducerFailure, Schema};
use crate::Error;

mod dag;
pub(crate) use dag::{Dag, Discoveries, FootprintIndex, FootprintWire, Item, Projections};
mod order;
pub(crate) use order::order_in_target;

pub(crate) type Visible<'a> = dyn Fn(worth_id::EntityId) -> Result<bool, Error> + 'a;

/// Only a completed callback contributes work. A replay still settles its
/// node, including equality decisions and child notifications.
pub(crate) enum WaveWork {
    NoCallback,
    Executed(Probes),
}

pub(crate) type OrderKey = (usize, u64, u16, u16);
impl DerivedState {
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
        impl Fn(NodeId, &mut GraphReads<'_>) -> Result<(Produced, WaveWork), worth_signal::Pending>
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
                return Ok((value, WaveWork::NoCallback));
            }
            let Some(compute) = ready.get(&node) else {
                let fault = ProducerFailure::Refused("unknown wave target".into());
                return Ok((Err(fault), WaveWork::NoCallback));
            };
            let (value, probes) = match parents {
                Some(parents) => parents.run(node, |parent| compute(reads, roots, Some(parent))),
                None => compute(reads, roots, None),
            }?;
            Ok((value, WaveWork::Executed(probes)))
        })
    }

    pub(crate) fn finish_bucket(
        &mut self,
        nodes: &[NodeId],
        settled: worth_signal::SettleReport<Produced>,
        records: Vec<(NodeId, WaveWork)>,
        report: &mut DerivedReport,
        canonical: bool,
    ) -> Result<Vec<NodeId>, Error> {
        report.phases = report.phases.max(1);
        self.record_settlement(&settled, report, canonical, Some(&records));
        let mut accepted = Vec::new();
        for &node in nodes {
            if self.graph.is_current(node).map_err(signal)? {
                accepted.push(node);
            }
        }
        Ok(accepted)
    }
}
