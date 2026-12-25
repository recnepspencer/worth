//! A Kahn frontier owns one refined stage of a ready rank prefix or the
//! whole authored chain. Emitted subjects join
//! their root before it releases dependents. Only newly marked targets
//! enter the queue after publication, including index projections.
mod prefix;
use super::{Error, NodeId, Publication, Schema, Stages, Target, Work};
use crate::constraints::{preview_sees, Observes};
use crate::derived::{
    signal,
    wave::{order_of, Dag, Discoveries, Item},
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
                let item = state.item(schema, &stages.materialized.1, node)?;
                if !preview_sees(self.preview.as_ref(), item.1)? {
                    continue;
                }
                if let Some(current) = self.stage {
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
                // Publication woke a reader from this wave. Rebuild the
                // frontier after recording all reads of the old snapshot.
                if self.completed.contains_key(&target) {
                    self.rescan = true;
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
        queue.enqueue(stages, &schema, nodes)?;
        stages.entered = Some(Vec::new());

        while !queue.rescan && !queue.roots.is_empty() {
            let (mut dag, count) = stages.state.footprints.plan(
                (&schema, Some(stage), &prefix.discovered),
                (self.tx.rows.base(), &stages.materialized.1),
                &queue.roots,
                &mut stages.projected,
                work,
                &|id| preview_sees(queue.preview.as_ref(), id),
            )?;
            self.report.footprint_updates += count;
            self.drain(stages, work, &mut queue, &mut dag, &mut prefix.discovered)?;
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
        discovered: &mut Discoveries,
    ) -> Result<(), Error> {
        loop {
            let wave = dag.take_wave()?;
            queue.completed.clear();
            if wave.is_empty() {
                return Ok(());
            }
            let mut executed = BTreeSet::new();
            let mut refusals = Vec::new();
            let before = stages.materialized.1.clone();
            let old = super::ranked::staged(&stages.indexes)?.clone();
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
                let indexes = super::ranked::staged(&stages.indexes)?;
                let width = nodes.len().min(work.policy().max_workers().get());
                if ranked {
                    self.report.max_in_flight = self.report.max_in_flight.max(width);
                }
                let state = &mut stages.state;
                let rows = &stages.materialized.1;
                let (accepted, waits) = state.settle_bucket(
                    nodes,
                    (rows, indexes),
                    work,
                    self.report,
                    stages.canonical,
                )?;
                for (node, upstream) in waits {
                    if let Some(target) = state.target_of(node) {
                        if let Some(reader) = members.remove(&target) {
                            let writer = state.item(&self.tx.schema, rows, upstream)?;
                            if state.output_of(node).map(|k| k.cluster())
                                != state.output_of(upstream).map(|k| k.cluster())
                            {
                                return Err(Error::ReleaseUnavailable);
                            }
                            discovered.record(writer, reader, target, work)?;
                            queue.rescan = true;
                        } else {
                            queue.blocked.insert(target);
                        }
                    }
                }
                if accepted.is_empty() {
                    continue;
                }
                // A frontier can run several layers for one root, then
                // rescan before releasing it. Projections have no members.
                executed.extend(members.values().copied());
                let defer = ranked.then_some(&mut refusals);
                if !self.publish(stages, accepted, Vec::new(), defer)? {
                    let sees = |id| preview_sees(self.tx.previewer.as_ref(), id);
                    let pending = stages
                        .state
                        .settling(&self.tx.schema, &stages.materialized.1, Some(&sees))
                        .map(|entry| entry.map(|(node, _, _)| node))
                        .collect::<Result<_, _>>()?;
                    replan |= queue.enqueue(stages, &self.tx.schema, pending)?;
                    continue;
                }
                queue.completed.extend(members);
                if ranked {
                    queue.projections.append(&mut queue.blocked);
                }
                let entered = stages.entered.replace(Vec::new()).unwrap_or_default();
                replan |= queue.enqueue(stages, &self.tx.schema, entered)?;
            }
            if !queue.completed.is_empty() {
                let writes = stages
                    .materialized
                    .0
                    .get(start..)
                    .ok_or(Error::Corrupt("missing wave"))?;
                stages.state.discover_footprints(
                    &self.tx.schema,
                    (&before, &old),
                    (
                        &stages.materialized.1,
                        super::ranked::staged(&stages.indexes)?,
                    ),
                    writes,
                    &queue.completed,
                    &|id| preview_sees(queue.preview.as_ref(), id),
                    (discovered, work),
                )?;
            }
            if !executed.is_empty() {
                self.report.dag_waves += 1;
                self.report.dag_nodes_executed += executed.len();
            }
            queue.rescan |= discovered.retry(&mut stages.state)?;
            for target in refusals {
                if let Some(node) = stages.state.node_of(target)
                    && stages.state.graph.is_current(node).map_err(signal)?
                {
                    queue.rescan |= !self.publish(stages, vec![node], Vec::new(), None)?;
                }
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
