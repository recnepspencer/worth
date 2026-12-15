//! A Kahn frontier owns one refined stage of a ready rank prefix or the
//! whole authored chain. Emitted subjects join
//! their root before it releases dependents. Only newly marked targets
//! enter the queue after publication, including index projections.
mod prefix;
use super::{Error, NodeId, Publication, Schema, Stages, Target, Work};
use crate::constraints::{preview_sees, Observes};
use crate::derived::{
    signal,
    wave::{Dag, Item},
};
use crate::schema::Order;
use std::collections::{BTreeMap, BTreeSet};

impl Stages<'_> {
    pub(super) fn restore_footprints(&mut self, tx: &super::Tx) -> Result<(), Error> {
        self.state
            .footprints
            .ensure(&tx.schema, tx.rows.base(), &|id| {
                preview_sees(tx.previewer.as_ref(), id)
            })
    }

    pub(super) fn finish_footprints(&mut self, tx: &super::Tx) -> Result<usize, Error> {
        if !tx.schema.has_footprints() {
            return Ok(0);
        }
        self.state.footprints.update(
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
        for node in self.state.unsettled() {
            let Some((decl, id)) = self.state.target_of(node) else {
                continue;
            };
            let d = tx.schema.numbered(decl)?;
            if matches!(d.order, Order::Unranked) && d.fixed.is_none() {
                return Ok(true);
            }
            let root = self
                .state
                .preview_root(&tx.schema, &self.materialized.1, node, id)?;
            if preview_sees(tx.previewer.as_ref(), root)? {
                return Ok(true);
            }
        }
        Ok(false)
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
        stages: &Stages<'_>,
        schema: &Schema,
        nodes: Vec<NodeId>,
        published: &BTreeSet<Target>,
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
                    // A newly woken lower stage may depend on this very
                    // publication. A reader already accepted before its
                    // writer, however, had an uncovered dependency.
                    if stage < current && published.contains(&target) {
                        return Err(Error::FootprintViolation);
                    }
                    if !self.prefix.contains(&item) || stage < current {
                        self.rescan |= stages.entered.is_some();
                        continue;
                    }
                    if stage > current {
                        // Still marked in the graph. Its own frontier will
                        // plan after all lower-stage publications.
                        continue;
                    }
                }
                // commit_phase routes changed rows/ranges through the graph's
                // recorded reads and both posting images through Subscriptions.
                // An accepted reader in that delta saw an incomplete prefix.
                if self.completed.contains_key(&target) {
                    return Err(Error::FootprintViolation);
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
                nodes.push(node);
                if matches!(schema.numbered(target.0)?.order, Order::Ranked { .. }) {
                    let item = stages.state.item(schema, &stages.materialized.1, node)?;
                    members.insert(target, item);
                }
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
    ) -> Result<(), Error> {
        let schema = self.tx.schema.clone();
        let mut queue = Frontier {
            preview: self.tx.previewer.clone(),
            ..Default::default()
        };
        if schema.refined() {
            self.select_prefix(stages, &nodes, work, &mut queue)?;
        }
        let stage = queue.stage.unwrap_or_default();
        queue.enqueue(stages, &schema, nodes, self.targets)?;
        // Only projections downstream of the roots that are actually
        // restarting can be stale. Retain completed prerequisite images.
        if queue.stage.is_some() {
            for (_, images) in stages
                .projected
                .range_mut((std::ops::Bound::Excluded(stage), std::ops::Bound::Unbounded))
            {
                for item in queue.roots.keys() {
                    images.remove(item);
                }
            }
        }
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
            self.report.dag_waves += 1;
            self.report.dag_nodes_executed += wave.len();
            let before = stages.materialized.1.clone();
            let start = stages.materialized.0.len();

            let mut replan = false;
            loop {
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
                if !self.publish(stages, settled, Vec::new())? {
                    replan |= queue.enqueue(
                        stages,
                        &self.tx.schema,
                        stages.state.unsettled(),
                        self.targets,
                    )?;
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
            for item in wave {
                queue.roots.remove(&item);
                queue.pending.remove(&item);
                dag.release(item)?;
            }
            if replan || queue.rescan {
                return Ok(());
            }
        }
    }
}
