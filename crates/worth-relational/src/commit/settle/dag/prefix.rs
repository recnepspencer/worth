//! An authored dependency can cross the whole stage chain. A root ready
//! in the authored graph must still wait behind a blocked lower rank:
//! that rank's eventual derived extent may intersect it. Take only the
//! contiguous ready prefix in each disclosure partition.
use super::{
    preview_sees, BTreeMap, Error, Frontier, Item, NodeId, Order, Publication, Stages, Work,
};

impl Publication<'_> {
    pub(super) fn select_prefix(
        &mut self,
        stages: &mut Stages<'_>,
        nodes: &[NodeId],
        work: &Work,
        queue: &mut Frontier,
    ) -> Result<(), Error> {
        let schema = &self.tx.schema;
        let mut pending = BTreeMap::<Item, (u64, u16)>::new();
        let mut inputs = BTreeMap::new();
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
            let cluster = stages
                .state
                .output_of(node)
                .ok_or(Error::Corrupt("missing rank partition"))?
                .cluster();
            let first = pending.entry(item).or_insert((cluster, stage));
            first.1 = first.1.min(stage);
            if schema.prerequisite_stage(item.1.table()).is_some() {
                inputs.insert(item, cluster);
            }
        }
        let mut blocked = BTreeMap::<u64, u64>::new();
        let (mut dag, count) = stages.state.footprints.plan(
            (schema, None),
            (self.tx.rows.base(), &stages.materialized.1),
            &inputs,
            &mut stages.projected,
            work,
            &|id| preview_sees(queue.preview.as_ref(), id),
        )?;
        self.report.footprint_updates += count;
        let ready = dag.take_wave()?;
        for (item, cluster) in inputs {
            if !ready.contains(&item) {
                blocked.entry(cluster).or_insert(item.0);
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
