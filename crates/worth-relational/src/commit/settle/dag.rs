//! A Kahn frontier owns one refined stage of a ready rank prefix or the
//! whole authored chain. Emitted subjects join
//! their root before it releases dependents. Only newly marked targets
//! enter the queue after publication, including index projections.
mod prefix;
use super::{Error, NodeId, Publication, Schema, Stages, Target, Work};
use crate::constraints::{preview_sees, Observes};
use crate::derived::{
    signal,
    wave::{order_of, Dag, Item},
};
use crate::schema::Order;
pub(super) use prefix::Prefix;
use std::collections::{BTreeMap, BTreeSet};

impl Stages<'_> {
    /// Planning needs every image of the head it starts from.
    pub(super) fn restore_footprints(&mut self, tx: &super::Tx) -> Result<(), Error> {
        let sees = |id| preview_sees(tx.previewer.as_ref(), id);
        let base = tx.rows.base();
        self.state
            .footprints
            .sync_keys(&tx.schema, base, [], None, &sees)
            .map(drop)
    }

    pub(super) fn finish_footprints(&mut self, tx: &super::Tx) -> Result<usize, Error> {
        self.state.footprints.sync_keys(
            &tx.schema,
            &self.materialized.1,
            self.materialized.0.iter().map(|c| c.key),
            Some(&self.projected),
            &|id| preview_sees(tx.previewer.as_ref(), id),
        )
    }

    // Withheld graph marks are inert in a disclosed preview. They must
    // neither restart dispatch nor skip the visible name sweep.
    pub(super) fn pending(&self, tx: &super::Tx) -> Result<bool, Error> {
        if tx.previewer.is_none() || !tx.schema.has_footprints() {
            return Ok(self.state.has_unsettled());
        }
        let sees = |id| preview_sees(tx.previewer.as_ref(), id);
        let mut settling = self
            .state
            .settling(&tx.schema, &self.materialized.1, Some(&sees));
        Ok(settling.next().transpose()?.is_some())
    }
}

#[derive(Default)]
struct Frontier {
    stage: Option<u16>,
    prefix: BTreeSet<Item>,
    rescan: bool,
    restarting: BTreeSet<Item>,
    roots: BTreeMap<Item, u64>,
    pending: BTreeMap<Item, BTreeMap<u16, BTreeSet<Target>>>,
    projections: BTreeSet<Target>,
    completed: BTreeMap<Target, Item>,
    preview: Option<Observes>,
    blocked: BTreeSet<Target>,
}

impl Frontier {
    fn enqueue(
        &mut self,
        stages: &mut Stages<'_>,
        schema: &Schema,
        nodes: Vec<NodeId>,
        published: &BTreeSet<Target>,
    ) -> Result<bool, Error> {
        let state = &stages.state;
        let mut added = false;
        let mut repeated = BTreeSet::new();
        for node in nodes {
            let Some(target) = state.target_of(node) else {
                continue;
            };
            if state.graph.is_current(node).map_err(signal)? {
                continue;
            }
            let d = schema.numbered(target.0)?;
            if let Order::Ranked { stage, .. } = d.order {
                let item = state.item(schema, &stages.materialized.1, node)?;
                if !preview_sees(self.preview.as_ref(), item.1)? {
                    continue;
                }
                if let Some(current) = self.stage {
                    if stage < current && published.contains(&target) {
                        // A clean writer can wake through another stage.
                        // Check the previously recorded dependencies against
                        // the new postings, including formerly empty probes.
                        // Unrelated writers in the wave need no reader edge.
                        let rows = &stages.materialized.1;
                        state
                            .verify_footprints(
                                schema,
                                (rows, rows),
                                stages
                                    .indexes
                                    .as_ref()
                                    .ok_or(Error::Corrupt("missing DAG roots"))?,
                                &[],
                                &BTreeMap::from([(target, item)]),
                                &|id| preview_sees(self.preview.as_ref(), id),
                            )
                            .map_err(|error| {
                                if matches!(error, Error::Producer(_)) {
                                    Error::FootprintViolation
                                } else {
                                    error
                                }
                            })?;
                        self.restarting.insert(item);
                    }
                    if stage <= current {
                        // Includes mid-drain arrivals and deferred restarts.
                        // A higher layer may already have been planned from
                        // the previous output without ever having run.
                        for (_, images) in stages.projected.range_mut((
                            std::ops::Bound::Excluded(stage),
                            std::ops::Bound::Unbounded,
                        )) {
                            if let Some(image) = images.get_mut(&item) {
                                image.invalidate();
                            }
                        }
                    }
                    if !self.prefix.contains(&item) || stage < current {
                        self.rescan |= stages.entered.is_some();
                        continue;
                    }
                    // Later stages already wait for a new frontier and its
                    // name boundary. They cannot interrupt this stage.
                    if stage > current {
                        continue;
                    }
                }
                if state.holds(order_of(d, item.0)) {
                    // Still marked; it runs once the earlier names settle.
                    // A later root of this queue may read what it publishes,
                    // so none runs before the hold is weighed again.
                    self.rescan |= stages.entered.is_some();
                    continue;
                }
                // Graph invalidation brings along the placement's whole
                // downstream chain. Attribute these marks after seeing the
                // entire delta, independent of node registration order.
                if self.completed.contains_key(&target) {
                    repeated.insert(item);
                    continue;
                }
                let key = state
                    .output_of(node)
                    .ok_or(Error::Corrupt("missing output key"))?;
                added |= self.roots.insert(item, key.cluster()).is_none();
                self.pending
                    .entry(item)
                    .or_default()
                    .entry(stage)
                    .or_default()
                    .insert(target);
            } else if d.fixed.is_some() || matches!(d.order, Order::Index(_)) {
                let root = state.preview_root(schema, &stages.materialized.1, node, target.1)?;
                if preview_sees(self.preview.as_ref(), root)? {
                    self.projections.insert(target);
                }
            }
        }
        // Direct conflicts are still checked against this wave's writes
        // in drain. Only a validated restart can defer a completed target.
        if !repeated.is_subset(&self.restarting) {
            return Err(Error::FootprintViolation);
        }
        Ok(added)
    }

    fn bind_layer(
        &mut self,
        stages: &Stages<'_>,
        schema: &Schema,
        targets: Vec<Target>,
        members: &mut BTreeMap<Target, Item>,
    ) -> Result<Vec<NodeId>, Error> {
        let mut nodes = Vec::new();
        for target in targets {
            let Some(node) = stages.state.node_of(target) else {
                continue;
            };
            if !stages.state.graph.is_current(node).map_err(signal)? {
                let decl = schema.numbered(target.0)?;
                if matches!(decl.order, Order::Ranked { .. }) {
                    let item = stages.state.item(schema, &stages.materialized.1, node)?;
                    // An emitter woken since enqueue may now hold this
                    // layer. Leave its marks for the next frontier.
                    if stages.state.holds(order_of(decl, item.0)) {
                        self.rescan = true;
                        return Ok(Vec::new());
                    }
                    members.insert(target, item);
                }
                nodes.push(node);
            }
        }
        Ok(nodes)
    }

    fn next(&mut self, wave: &BTreeSet<Item>) -> Vec<Target> {
        if !self.projections.is_empty() {
            return std::mem::take(&mut self.projections).into_iter().collect();
        }
        let first = wave
            .iter()
            .filter_map(|i| self.pending.get(i)?.keys().next().copied())
            .min();
        let mut targets = Vec::new();
        for item in wave {
            if let Some(stages) = self.pending.get_mut(item)
                && stages.keys().next().copied() == first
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
        prefix: &mut Prefix,
    ) -> Result<(), Error> {
        let schema = self.tx.schema.clone();
        let mut queue = Frontier {
            preview: self.tx.previewer.clone(),
            ..Default::default()
        };
        if schema.refined() {
            self.select_prefix(stages, &nodes, work, &mut queue, prefix)?;
        }
        let stage = queue.stage.unwrap_or_default();
        queue.enqueue(stages, &schema, nodes, self.targets)?;
        stages.entered = Some(Vec::new());

        while !queue.rescan && !queue.roots.is_empty() {
            let (mut dag, count) = stages.state.footprints.plan(
                (&schema, Some(stage)),
                (self.tx.rows.base(), &stages.materialized.1),
                &queue.roots,
                &mut stages.projected,
                work,
                &|id| preview_sees(queue.preview.as_ref(), id),
            )?;
            self.report.footprint_updates += count;
            self.drain(stages, work, &mut queue, &mut dag)?;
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
    ) -> Result<(), Error> {
        loop {
            let wave = dag.take_wave()?;
            queue.completed.clear();
            if wave.is_empty() {
                return Ok(());
            }
            let mut executed = BTreeSet::new();
            let before = stages.materialized.1.clone();
            let start = stages.materialized.0.len();

            let mut replan = false;
            while !queue.rescan {
                let ranked = queue.projections.is_empty();
                let mut members = BTreeMap::new();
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
                if ranked {
                    self.report.max_in_flight = self.report.max_in_flight.max(width);
                }
                let n = nodes.len();
                let nodes_for_retry = if ranked { Vec::new() } else { nodes.clone() };
                let settled = stages.state.settle_bucket(
                    nodes,
                    (&stages.materialized.1, indexes),
                    work,
                    self.report,
                    stages.canonical,
                )?;
                // A direct read of an outstanding producer blocks inside
                // worth-signal even if the callback catches the wait.
                if settled.len() != n {
                    if ranked {
                        return Err(Error::FootprintViolation);
                    }
                    for node in nodes_for_retry {
                        if !stages.state.graph.is_current(node).map_err(signal)?
                            && let Some(t) = stages.state.target_of(node)
                        {
                            queue.blocked.insert(t);
                        }
                    }
                }
                if settled.is_empty() {
                    continue;
                }
                // A frontier can run several layers for one root, then
                // rescan before releasing it. Projections have no members.
                executed.extend(members.values().copied());
                if !self.publish(stages, settled, Vec::new())? {
                    let sees = |id| preview_sees(self.tx.previewer.as_ref(), id);
                    let pending = stages
                        .state
                        .settling(&self.tx.schema, &stages.materialized.1, Some(&sees))
                        .map(|entry| entry.map(|(node, _, _)| node))
                        .collect::<Result<_, _>>()?;
                    replan |= queue.enqueue(stages, &self.tx.schema, pending, self.targets)?;
                    continue;
                }
                queue.completed.extend(members);
                if ranked {
                    queue.projections.append(&mut queue.blocked);
                }
                let entered = stages.entered.replace(Vec::new()).unwrap_or_default();
                replan |= queue.enqueue(stages, &self.tx.schema, entered, self.targets)?;
            }
            if wave.len() > 1 || queue.stage.is_some() {
                let writes = stages
                    .materialized
                    .0
                    .get(start..)
                    .ok_or(Error::Corrupt("missing wave"))?;
                stages.state.verify_footprints(
                    &self.tx.schema,
                    (&before, &stages.materialized.1),
                    stages
                        .indexes
                        .as_ref()
                        .ok_or(Error::Corrupt("missing DAG roots"))?,
                    writes,
                    &queue.completed,
                    &|id| preview_sees(queue.preview.as_ref(), id),
                )?;
            }
            if !executed.is_empty() {
                self.report.dag_waves += 1;
                self.report.dag_nodes_executed += executed.len();
            }
            if queue.rescan {
                return Ok(());
            }
            for item in wave {
                queue.roots.remove(&item);
                queue.pending.remove(&item);
                dag.release(item)?;
            }
            if replan {
                return Ok(());
            }
        }
    }
}
