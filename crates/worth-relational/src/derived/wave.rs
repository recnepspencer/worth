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
mod hold;
pub(crate) use hold::{is_scalar, order_in_target, order_of, Hold};

pub(crate) type Visible<'a> = dyn Fn(worth_id::EntityId) -> Result<bool, Error> + 'a;

pub(crate) enum Dispatch<'a> {
    Commit,
    Preview(Option<&'a Visible<'a>>),
}

impl<'a> Dispatch<'a> {
    pub(crate) fn of(canonical: bool, preview: Option<&'a Visible<'a>>) -> Self {
        if canonical {
            Self::Commit
        } else {
            Self::Preview(preview)
        }
    }
}

pub(crate) type OrderKey = (u8, u64, u16);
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
