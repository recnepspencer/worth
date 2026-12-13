//! Each accepted wave releases its materialized keys before later readers
//! run. A blocked projection or writer may need a later scalar. Index
//! reductions wait for all writers, including newly emitted subjects.
use super::{signal, DerivedReport, DerivedState};
use crate::indexes::{rank_of, IndexSet};
use crate::rows::RowSpace;
use crate::schema::{Order, ProducerFailure, Schema};
use crate::Error;
use std::collections::BTreeMap;
use worth_exec::Work;
use worth_id::u32_to_usize;
use worth_signal::NodeId;

impl DerivedState {
    pub(crate) fn settle_stage(
        &mut self,
        schema: &Schema,
        rows: &RowSpace,
        indexes: &IndexSet,
        work: &Work,
        report: &mut DerivedReport,
    ) -> Result<Vec<NodeId>, Error> {
        let mut buckets = BTreeMap::<_, Vec<_>>::new();
        for node in self.unsettled() {
            let target = self
                .target_of(node)
                .ok_or(Error::Corrupt("missing producer target"))?;
            let decl = schema
                .derived()
                .get(u32_to_usize(target.0))
                .ok_or(Error::Corrupt("missing producer"))?;
            let order = match decl.order {
                Order::Ranked { stage, .. } => (1, rank_of(schema, rows, target.1)?, stage),
                Order::Index(_) => (0, 0, 0),
                Order::Unranked if decl.fixed.is_some() => (0, 0, 0),
                Order::Unranked if decl.terminal || !decl.emits.is_empty() => (2, 0, 0),
                Order::Unranked => (3, 0, 0),
            };
            buckets
                .entry(order)
                .or_default()
                .push((node, target.1, decl));
        }
        let mut cycle = None;
        let mut ranked = false;
        for ((tier, _, _), bucket) in buckets {
            // Never pass an unsettled rank/stage to run a later writer.
            if ranked && tier <= 2 {
                continue;
            }
            ranked |= tier == 1;
            // Only scalar dependencies may run ahead of pending writers.
            let blocked = cycle.is_some();
            let mut nodes = Vec::new();
            for (node, entity, decl) in bucket {
                if tier == 3 && decl.indexed > 1 && blocked {
                    continue;
                }
                nodes.push(node);
                let output = decl.output();
                cycle.get_or_insert(Error::DerivedCycle { entity, output });
            }
            if !nodes.is_empty() {
                let accepted = self.settle_bucket(nodes, (rows, indexes), work, report)?;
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
        let mut ready = BTreeMap::new();
        for &node in &nodes {
            ready.insert(node, self.bound(node)?);
        }
        let (settled, records) = (self.graph)
            .settle_wave(&nodes, work, |node, reads| match ready.get(&node) {
                Some(compute) => compute(reads, Some(roots)),
                None => Ok((
                    Err(ProducerFailure::Refused("unknown wave target".into())),
                    Vec::new(),
                )),
            })
            .map_err(signal)?;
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
        for node in nodes {
            if self.graph.is_current(node).map_err(signal)? {
                accepted.push(node);
            }
        }
        Ok(accepted)
    }
}
