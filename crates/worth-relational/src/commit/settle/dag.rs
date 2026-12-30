//! Drain a refined stage or an authored chain. Emitted subjects join
//! their root before it releases dependents.
mod front;
mod prefix;
mod waits;
use super::{ready::OrderedReady, Error, NodeId, Publication, Schema, Stages, Target, Work};
use crate::constraints::{preview_sees, Observes};
use crate::derived::{
    signal,
    wave::{Dag, Discoveries, Item},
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
        if tx.previewer.is_none() || !(tx.schema.has_footprints() || tx.schema.has_rank_parents()) {
            return Ok(self.state.has_unsettled());
        }
        let sees = |id| preview_sees(tx.previewer.as_ref(), id);
        let mut settling = self
            .state
            .settling(&tx.schema, &self.materialized.1, Some(&sees));
        Ok(settling.next().transpose()?.is_some())
    }
}

/// Preserve the shrinking footprint graph across waves. A newly dirty root
/// or a newly discovered conflict invalidates its reachability calculation.
struct Active {
    dag: Dag,
    pending: BTreeSet<Item>,
    wave: BTreeSet<Item>,
    level: Option<u16>,
}

impl Publication<'_> {
    fn ranked_wave(
        &mut self,
        stages: &mut Stages<'_>,
        ranked: &mut super::ready::Ranked,
        prefix: &mut Prefix,
        work: &Work,
        nodes: &mut Vec<NodeId>,
    ) -> Result<(), Error> {
        let schema = self.tx.schema.clone();
        let preview = self.tx.previewer.clone();
        if let Some(active) = &mut prefix.active {
            let mut changed = false;
            for item in ranked.changed() {
                if let Some((_, level)) = ranked.first(item) {
                    if !active.pending.contains(&item) || active.level.is_some_and(|at| level != at)
                    {
                        changed = true;
                        break;
                    }
                } else if active.pending.remove(&item) {
                    active.wave.remove(&item);
                    active.dag.release(item)?;
                }
            }
            if active.level.is_none() {
                ranked.take_touched();
            }
            if changed || active.pending.is_empty() {
                prefix.active = None;
            }
        }
        if prefix.active.is_none() {
            let mut roots = BTreeMap::new();
            let level = if schema.refined() {
                let (level, chosen) =
                    self.select_prefix(stages, ranked, work, preview.as_ref(), prefix)?;
                for node in chosen {
                    let item = stages.state.item(&schema, &stages.materialized.1, node)?;
                    roots.insert(item, stages.state.partition(node)?);
                }
                Some(level)
            } else {
                roots.extend(ranked.items());
                ranked.take_touched();
                None
            };
            let (dag, count) = stages.state.footprints.plan(
                (&schema, Some(level.unwrap_or_default()), &prefix.discovered),
                (self.tx.rows.base(), &stages.materialized.1),
                &roots,
                &mut stages.projected,
                work,
                &|id| preview_sees(preview.as_ref(), id),
            )?;
            self.report.footprint_updates += count;
            prefix.active = Some(Active {
                dag,
                pending: roots.into_keys().collect(),
                wave: BTreeSet::new(),
                level,
            });
        }
        let active = prefix
            .active
            .as_mut()
            .ok_or(Error::Corrupt("missing footprint plan"))?;
        if active.wave.is_empty() {
            active.wave = active.dag.take_wave()?;
        }
        // A disjoint footprint does not imply disjoint lineage. A reader of
        // earlier names must see their retirement on the first invocation.
        let mut emitting = BTreeMap::new();
        for &item in &active.wave {
            let Some((partition, level)) = ranked.first(item) else {
                continue;
            };
            for node in ranked.at(item, level) {
                let target = stages
                    .state
                    .target_of(node)
                    .ok_or(Error::Corrupt("missing ranked node"))?;
                let d = schema.numbered(target.0)?;
                let waits = d.observations().any(|(input, reach)| {
                    let (crate::Observed::Names(table), crate::Reach::EarlierRanks) =
                        (input, reach)
                    else {
                        return false;
                    };
                    let Some(writer) = schema.emitter(table) else {
                        return false;
                    };
                    writer != d.output()
                        && emitting
                            .get(&(partition, writer))
                            .is_some_and(|&first| first < item.0)
                });
                if !d.emits.is_empty() {
                    emitting.entry((partition, d.output())).or_insert(item.0);
                }
                if !waits {
                    nodes.push(node);
                }
            }
        }
        Ok(())
    }

    /// All open components contribute to the same ordered work batch.
    pub(super) fn wave(
        &mut self,
        stages: &mut Stages<'_>,
        ready: &mut OrderedReady,
        work: &Work,
        prefixes: &mut BTreeMap<usize, Prefix>,
        parents: &crate::schema::Parents<'_>,
    ) -> Result<bool, Error> {
        let schema = self.tx.schema.clone();
        let mut wave = ready.frontier(&schema, self.names.unfinished(), false)?;
        for &group in &wave.ranked {
            let prefix = prefixes.entry(group).or_default();
            let ranked = ready
                .ranked
                .get_mut(&group)
                .ok_or(Error::Corrupt("missing ranked group"))?;
            self.ranked_wave(stages, ranked, prefix, work, &mut wave.nodes)?;
            ready.visits += std::mem::take(&mut prefix.visits);
        }
        let mut waiting = BTreeMap::new();
        let parts = stages
            .state
            .rehearsed(&wave.nodes, &stages.materialized.1, &mut waiting)?;
        if !waiting.is_empty() {
            wave.nodes.retain(|node| !waiting.contains_key(node));
            for (node, (writer, group)) in waiting {
                ready.park(node, writer, group);
            }
        }
        if wave.nodes.is_empty() {
            if let Some(node) = ready.parked_cycle()
                && let Some(target) = stages.state.target_of(node)
            {
                return Err(Error::DerivedCycle {
                    entity: target.1,
                    output: schema.numbered(target.0)?.output(),
                });
            }
            return Ok(false);
        }
        ready.canonical(&stages.state, &mut wave.nodes);
        let before = stages.materialized.1.clone();
        let old = stages.indexes.clone();
        let start = stages.materialized.0.len();
        let mut members = BTreeMap::<usize, BTreeMap<Target, Item>>::new();
        let mut executed = BTreeSet::new();
        let state = &mut stages.state;
        let mut accepted = Vec::new();
        let mut waits = Vec::new();
        let (hidden, visible): (Vec<_>, Vec<_>) = wave
            .nodes
            .iter()
            .copied()
            .partition(|&node| state.target_of(node).is_some_and(|t| state.witnesses(t)));
        let mut silent = super::DerivedReport::default();
        let mut public = None;
        for (batch, report, disclose) in [
            (visible, &mut *self.report, true),
            (hidden, &mut silent, false),
        ] {
            if batch.is_empty() {
                continue;
            }
            let (done, settled) = state.settle_bucket(
                &batch,
                (&before, &old),
                work,
                report,
                stages.canonical,
                (parents, &parts),
            )?;
            accepted.extend(done);
            waits.extend_from_slice(settled.waits());
            if disclose {
                public = Some(settled);
            }
        }
        let mut retry = false;
        for (node, upstream) in waits {
            let Some(target) = state.target_of(node) else {
                continue;
            };
            let d = schema.numbered(target.0)?;
            if !wave.ranked.contains(&d.group) {
                if !state.graph.is_current(upstream).unwrap_or(true) {
                    ready.park(node, upstream, d.group);
                }
                continue;
            }
            if let Some(t) = state.target_of(upstream)
                && schema.numbered(t.0)?.group != d.group
            {
                return Err(Error::Schema("undeclared cross-group producer input"));
            }
            if state.partition(node)? != state.partition(upstream)? {
                return Err(Error::ReleaseUnavailable);
            }
            let prefix = prefixes.entry(d.group).or_default();
            let writer = state.item(&schema, &before, upstream)?;
            let reader = state.item(&schema, &before, node)?;
            let discovered = &mut prefix.discovered;
            discovered.record(writer, reader, Some(target), work)?;
            self.require_order(discovered, work)?;
            prefix.active = None;
            retry = true;
        }
        if accepted.is_empty() && !retry {
            let node = ready
                .parked_cycle()
                .or_else(|| wave.nodes.first().copied())
                .ok_or(Error::Corrupt("empty wave"))?;
            let t = state
                .target_of(node)
                .ok_or(Error::Corrupt("missing producer"))?;
            return Err(Error::DerivedCycle {
                entity: t.1,
                output: schema.numbered(t.0)?.output(),
            });
        }
        ready.canonical(state, &mut accepted);
        for &node in &accepted {
            if let Some(target) = state.target_of(node) {
                let d = schema.numbered(target.0)?;
                if matches!(d.order, Order::Ranked { .. }) {
                    let item = state.item(&schema, &before, node)?;
                    if d.fixed.is_some() {
                        continue;
                    }
                    executed.insert(item);
                    members.entry(d.group).or_default().insert(target, item);
                }
            }
        }
        let mut refusals = Vec::new();
        let defer = (!members.is_empty()).then_some(&mut refusals);
        let cutoffs: &[NodeId] = public.as_ref().map_or(&[], |result| result.cut_off_nodes());
        if !self.publish(stages, accepted, cutoffs, defer)? {
            stages.reseeded = true;
            for prefix in prefixes.values_mut() {
                prefix.active = None;
            }
            return Ok(true);
        }
        if !executed.is_empty() {
            self.report.dag_waves += 1;
            self.report.dag_nodes_executed += executed.len();
        }
        let writes = stages
            .materialized
            .0
            .get(start..)
            .ok_or(Error::Corrupt("missing wave"))?;
        // A cut invalidates every cached image that consumes a changed
        // scalar, even if the root was already queued at a later level.
        for write in writes {
            for level in schema.footprint_moves(&write.key) {
                if let Some(images) = stages.projected.get_mut(&level)
                    && let Some(rank) = schema.rank_field(write.key.entity().table())
                    && write.key.aspect() != rank
                    && write.key.bundled()
                    && let Ok(at) =
                        crate::indexes::rank_of(&schema, &stages.materialized.1, write.key.entity())
                    && let Some(image) = images.get_mut(&(at, write.key.entity()))
                {
                    image.invalidate();
                }
            }
        }
        for (group, completed) in members {
            let prefix = prefixes.entry(group).or_default();
            stages.state.discover_footprints(
                &schema,
                (&before, &old),
                (&stages.materialized.1, &stages.indexes),
                writes,
                &completed,
                &|id| preview_sees(self.tx.previewer.as_ref(), id),
                (&mut prefix.discovered, work),
            )?;
            self.require_order(&mut prefix.discovered, work)?;
        }
        for group in wave.ranked {
            let prefix = prefixes.entry(group).or_default();
            if prefix.discovered.retry(&mut stages.state)? {
                prefix.active = None;
            }
        }
        for target in refusals {
            if let Some(node) = stages.state.node_of(target)
                && stages.state.graph.is_current(node).map_err(signal)?
            {
                let d = schema.numbered(target.0)?;
                let prefix = prefixes.entry(d.group).or_default();
                if matches!(d.order, Order::Ranked { .. })
                    && self.wait_for_prefix(stages, node, &mut prefix.discovered, work)?
                {
                    stages.state.graph.reschedule(&[node]).map_err(signal)?;
                    prefix.active = None;
                } else {
                    let grew = !self.publish(stages, vec![node], &[], None)?;
                    stages.reseeded |= grew;
                }
            }
        }
        ready.release(&stages.state, &wave.nodes, &mut stages.ready_entered);
        ready.leave(&stages.state, &wave.nodes);
        Ok(true)
    }
}
