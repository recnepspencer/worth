//! A Kahn frontier owns all stages of its roots. Emitted subjects join
//! their root before it releases dependents. Only newly marked targets
//! enter the queue after publication, including index projections.
use super::{Error, NodeId, Publication, Schema, Stages, Target, Work};
use crate::derived::{
    signal,
    wave::{Dag, Item},
};
use crate::schema::Order;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default)]
struct Frontier {
    roots: BTreeMap<Item, u64>,
    pending: BTreeMap<Item, BTreeMap<u16, BTreeSet<Target>>>,
    projections: BTreeSet<Target>,
    completed: BTreeSet<Target>,
}

impl Frontier {
    fn enqueue(
        &mut self,
        stages: &Stages<'_>,
        schema: &Schema,
        nodes: Vec<NodeId>,
    ) -> Result<bool, Error> {
        let state = &stages.state;
        let mut added = false;
        for node in nodes {
            let Some(target) = state.target_of(node) else {
                continue;
            };
            if state.graph.is_current(node).map_err(signal)? {
                continue;
            }
            let d = schema.numbered(target.0)?;
            if let Order::Ranked { stage, .. } = d.order {
                // commit_phase routes changed rows/ranges through the graph's
                // recorded reads and both posting images through Subscriptions.
                // An accepted reader in that delta saw an incomplete prefix.
                if self.completed.contains(&target) {
                    return Err(Error::FootprintViolation);
                }
                let key = state
                    .output_of(node)
                    .ok_or(Error::Corrupt("missing output key"))?;
                let item = state.item(schema, &stages.materialized.1, node)?;
                added |= self.roots.insert(item, key.cluster()).is_none();
                self.pending
                    .entry(item)
                    .or_default()
                    .entry(stage)
                    .or_default()
                    .insert(target);
            } else if d.fixed.is_some() || matches!(d.order, Order::Index(_)) {
                self.projections.insert(target);
            }
        }
        Ok(added)
    }

    fn bind_layer(
        &mut self,
        stages: &Stages<'_>,
        schema: &Schema,
        targets: Vec<Target>,
        members: &mut BTreeMap<Target, u64>,
    ) -> Result<Vec<NodeId>, Error> {
        let mut nodes = Vec::new();
        for target in targets {
            let Some(node) = stages.state.node_of(target) else {
                continue;
            };
            if !stages.state.graph.is_current(node).map_err(signal)? {
                nodes.push(node);
                if matches!(schema.numbered(target.0)?.order, Order::Ranked { .. }) {
                    let item = stages.state.item(schema, &stages.materialized.1, node)?;
                    members.insert(target, item.0);
                    self.completed.insert(target);
                }
            }
        }
        Ok(nodes)
    }

    fn next(&mut self, wave: &BTreeSet<Item>) -> Vec<Target> {
        if !self.projections.is_empty() {
            return std::mem::take(&mut self.projections).into_iter().collect();
        }
        let mut targets = Vec::new();
        for item in wave {
            if let Some(stages) = self.pending.get_mut(item)
                && let Some((_, layer)) = stages.pop_first()
            {
                targets.extend(layer);
            }
        }
        targets
    }
}

impl Publication<'_> {
    pub(super) fn dag(
        &mut self,
        stages: &mut Stages<'_>,
        nodes: Vec<NodeId>,
        work: &Work,
    ) -> Result<(), Error> {
        let schema = self.tx.schema.clone();
        let mut queue = Frontier::default();
        queue.enqueue(stages, &schema, nodes)?;
        stages.entered = Some(Vec::new());
        let mut projected = BTreeSet::new();
        while !queue.roots.is_empty() {
            let count = projected.len();
            let mut dag = stages.state.footprints.plan(
                &schema,
                &stages.materialized.1,
                &queue.roots,
                &mut projected,
                work,
            )?;
            self.report.footprint_updates += projected.len() - count;
            if !self.drain(stages, work, &mut queue, &mut dag)? {
                // A previously unbound cold read expanded the graph. Its
                // target bindings and marks must be taken from that graph.
                break;
            }
        }
        stages.entered = None;
        Ok(())
    }

    fn drain(
        &mut self,
        stages: &mut Stages<'_>,
        work: &Work,
        queue: &mut Frontier,
        dag: &mut Dag,
    ) -> Result<bool, Error> {
        loop {
            let wave = dag.take_wave();
            if wave.is_empty() {
                return Ok(true);
            }
            self.report.dag_waves += 1;
            self.report.dag_nodes_executed += wave.len();
            let before = stages.materialized.1.clone();
            let start = stages.materialized.0.len();
            let mut members = BTreeMap::new();
            let mut replan = false;
            loop {
                let targets = queue.next(&wave);
                if targets.is_empty() {
                    break;
                }
                let nodes = queue.bind_layer(stages, &self.tx.schema, targets, &mut members)?;
                if nodes.is_empty() {
                    continue;
                }
                let indexes = stages
                    .indexes
                    .as_ref()
                    .ok_or(Error::Corrupt("missing DAG roots"))?;
                let width = nodes.len().min(work.policy().max_workers().get());
                self.report.max_in_flight = self.report.max_in_flight.max(width);
                let n = nodes.len();
                let settled = stages.state.settle_bucket(
                    nodes,
                    (&stages.materialized.1, indexes),
                    work,
                    self.report,
                )?;
                // A direct read of an outstanding producer blocks inside
                // worth-signal even if the callback catches the wait.
                if settled.len() != n {
                    return Err(Error::FootprintViolation);
                }
                if !self.publish(stages, settled, Vec::new())? {
                    return Ok(false);
                }
                let entered = stages.entered.replace(Vec::new()).unwrap_or_default();
                replan |= queue.enqueue(stages, &self.tx.schema, entered)?;
            }
            if wave.len() > 1 {
                let writes = stages
                    .materialized
                    .0
                    .get(start..)
                    .ok_or(Error::Corrupt("missing wave"))?;
                stages.state.verify_footprints(
                    &self.tx.schema,
                    (&before, &stages.materialized.1),
                    writes,
                    &members,
                )?;
            }
            for item in wave {
                queue.roots.remove(&item);
                queue.pending.remove(&item);
                dag.release(item)?;
            }
            if replan {
                return Ok(true);
            }
        }
    }
}
