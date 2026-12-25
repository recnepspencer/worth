//! An authored dependency can cross the whole stage chain. A root ready
//! in the authored graph must still wait behind a blocked lower rank:
//! that rank's eventual derived extent may intersect it. Take only the
//! contiguous ready prefix in each disclosure partition.
use super::{
    preview_sees, BTreeMap, Dag, Error, Frontier, Item, NodeId, Order, Publication, Stages, Work,
};

// Authored inputs are fixed throughout settlement. As long as the
// pending set only shrinks, peel completed roots from the original
// graph instead of re-projecting and intersecting the remaining suffix.
// A newly woken rank can turn a clean bridge into a writer or extend
// the partition's search bound. Rebuild reachability in that case.
#[derive(Default)]
pub(in super::super) struct Prefix {
    pub(super) discovered: super::Discoveries,
    roots: BTreeMap<Item, u64>,
    dag: Dag,
}

impl Publication<'_> {
    pub(super) fn wait_for_prefix(
        &self,
        stages: &Stages<'_>,
        node: NodeId,
        discovered: &mut super::Discoveries,
        work: &Work,
    ) -> Result<bool, Error> {
        // A miss has no posting to identify a future writer.
        // Order this refusal behind the whole outstanding prefix,
        // including ranks woken by discovery in this wave.
        let state = &stages.state;
        let schema = &self.tx.schema;
        let rows = &stages.materialized.1;
        let sees = |id| preview_sees(self.tx.previewer.as_ref(), id);
        let reader = state.item(schema, rows, node)?;
        let cluster = state.partition(node)?;
        let mut pending = false;
        for entry in state.settling(schema, rows, Some(&sees)) {
            let (other, _, decl) = entry?;
            if !matches!(decl.order, Order::Ranked { .. }) || state.partition(other)? != cluster {
                continue;
            }
            let writer = state.item(schema, rows, other)?;
            if writer.0 < reader.0 {
                // Retry the refused node once, even for an existing edge.
                discovered.record(writer, reader, None, work)?;
                pending = true;
            }
        }
        Ok(pending)
    }

    pub(super) fn select_prefix(
        &mut self,
        stages: &mut Stages<'_>,
        nodes: &[NodeId],
        work: &Work,
        queue: &mut Frontier,
        prefix: &mut Prefix,
    ) -> Result<(), Error> {
        let schema = &self.tx.schema;
        let mut pending = BTreeMap::<Item, (u64, u16)>::new();
        let mut inputs = BTreeMap::new();
        let mut chains = BTreeMap::new();
        // settle_stage already removed withheld roots. Include a root
        // whose only outstanding work is a later stage or an emitted child.
        for &node in nodes {
            let Some((n, _)) = stages.state.target_of(node) else {
                continue;
            };
            let Order::Ranked { stage, .. } = schema.numbered(n)?.order else {
                continue;
            };
            let item = stages.state.item(schema, &stages.materialized.1, node)?;
            let cluster = stages.state.partition(node)?;
            let first = pending.entry(item).or_insert((cluster, stage));
            first.1 = first.1.min(stage);
            // Authored-only schemas bypass this pass in Publication::dag.
            // A single-stage owner in a mixed schema likewise needs only
            // its ordinary Kahn frontier, even if its keys form long chains.
            let table = item.1.table();
            if *chains
                .entry(table)
                .or_insert_with(|| schema.cross_stage_owner(table))
            {
                inputs.insert(item, cluster);
            }
        }
        let mut blocked = BTreeMap::<u64, u64>::new();
        if inputs
            .iter()
            .any(|(item, owner)| prefix.roots.get(item) != Some(owner))
        {
            let (dag, count) = stages.state.footprints.plan(
                (schema, None, &prefix.discovered),
                (self.tx.rows.base(), &stages.materialized.1),
                &inputs,
                &mut stages.projected,
                work,
                &|id| preview_sees(queue.preview.as_ref(), id),
            )?;
            self.report.footprint_updates += count;
            prefix.dag = dag;
        } else if inputs.len() != prefix.roots.len() {
            for &item in prefix.roots.keys() {
                if !inputs.contains_key(&item)
                    && schema.prerequisite_stage(item.1.table()).is_some()
                {
                    prefix.dag.release(item)?;
                }
            }
        }
        prefix.roots = inputs;
        prefix.dag.take_wave()?;
        for (cluster, item) in prefix.dag.blocked() {
            blocked.entry(cluster).or_insert(item.0);
        }
        // A newly discovered dependency may cross a stage boundary
        // even when neither table declares a prerequisite projection.
        for (writer, reader) in &prefix.discovered.edges {
            if let Some(&(cluster, _)) = pending.get(writer)
                && pending.contains_key(reader)
            {
                let limit = blocked.entry(cluster).or_insert(reader.0);
                *limit = (*limit).min(reader.0);
            }
        }
        for (item, (cluster, stage)) in pending {
            if blocked.get(&cluster).is_none_or(|&limit| item.0 < limit) {
                queue.prefix.insert(item);
                queue.stage = Some(queue.stage.map_or(stage, |s| s.min(stage)));
            }
        }
        Ok(())
    }
}
