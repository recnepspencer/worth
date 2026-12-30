//! An authored dependency can cross the whole stage chain. A root ready
//! in the authored graph must still wait behind a blocked lower rank:
//! that rank's eventual derived extent may intersect it. Take only the
//! contiguous ready prefix in each disclosure partition.
use super::front::{Front, Moved};
use super::{preview_sees, Error, NodeId, Observes, Order, Publication, Stages, Work};
use crate::commit::settle::ready::Ranked;
use crate::schema::ProducerDefect;
use crate::schema::{Author, Disclosers, Fault, ProducerFailure};
use std::ops::Bound::{Excluded, Unbounded};

#[derive(Default)]
pub(in super::super) struct Prefix {
    pub(super) discovered: super::Discoveries,
    pub(super) front: Front,
    pub(super) visits: u64,
    pub(super) active: Option<super::Active>,
}

impl Publication<'_> {
    pub(super) fn wait_for_prefix(
        &self,
        stages: &Stages<'_>,
        node: NodeId,
        discovered: &mut super::Discoveries,
        work: &Work,
    ) -> Result<bool, Error> {
        // A miss cannot identify a future writer. Wait for all earlier ranks.
        let state = &stages.state;
        let schema = &self.tx.schema;
        let rows = &stages.materialized.1;
        let sees = |id| preview_sees(self.tx.previewer.as_ref(), id);
        let reader = state.item(schema, rows, node)?;
        let group = schema
            .numbered(
                state
                    .target_of(node)
                    .ok_or(Error::Corrupt("missing reader"))?
                    .0,
            )?
            .group;
        let cluster = state.partition(node)?;
        let mut pending = false;
        for entry in state.settling(schema, rows, Some(&sees)) {
            let (other, _, decl) = entry?;
            if decl.group != group
                || !matches!(decl.order, Order::Ranked { .. })
                || state.partition(other)? != cluster
            {
                continue;
            }
            let writer = state.item(schema, rows, other)?;
            if writer.0 < reader.0 {
                // Retry the refused node once, even for an existing edge.
                discovered.follow(writer, reader, work)?;
                pending = true;
            }
        }
        Ok(pending)
    }

    /// A settled reader that rests on a rank not strictly before its own has
    /// broken its declared order, as if the read itself had been refused.
    pub(super) fn require_order(
        &mut self,
        discovered: &mut super::Discoveries,
        work: &Work,
    ) -> Result<(), Error> {
        let Some(target) = discovered.out_of_order.take() else {
            return Ok(());
        };
        let author = Author {
            subject: target.1,
            output: self.tx.schema.numbered(target.0)?.output(),
        };
        let fault = Fault::Defect(ProducerDefect::OutOfOrder);
        let cohort = &mut self.names.cohort;
        let failure = ProducerFailure {
            author,
            disclosers: Disclosers::default(),
            fault,
        };
        cohort.fail(author, failure);
        cohort.judge(self.tx, work, None)?;
        Err(Error::ReleaseUnavailable)
    }

    /// The stage to dispatch, and the nodes of every root of the prefix
    /// that may run it. The ready set already left withheld roots out, and
    /// holds a root whose only outstanding work is a later stage or an
    /// emitted child.
    pub(super) fn select_prefix(
        &mut self,
        stages: &mut Stages<'_>,
        ranked: &mut Ranked,
        work: &Work,
        preview: Option<&Observes>,
        prefix: &mut Prefix,
    ) -> Result<(u16, Vec<NodeId>), Error> {
        let schema = &self.tx.schema;
        let front = &mut prefix.front;
        let Moved {
            mut partitions,
            replan,
        } = front.follow(schema, ranked)?;
        if replan {
            // Higher layers may already have plans from the old output.
            for (item, &(partition, stage)) in &front.pending {
                partitions.insert(partition);
                let later = stages.projected.range_mut((Excluded(stage), Unbounded));
                for image in later.filter_map(|(_, images)| images.get_mut(item)) {
                    image.invalidate();
                }
            }
            front.visits += worth_id::usize_to_u64(front.pending.len());
            let (dag, count) = stages.state.footprints.plan(
                (schema, None, &prefix.discovered),
                (self.tx.rows.base(), &stages.materialized.1),
                &front.roots,
                &mut stages.projected,
                work,
                &|id| preview_sees(preview, id),
            )?;
            self.report.footprint_updates += count;
            front.dag = dag;
        }
        front.dag.take_wave()?;
        // Discovery crosses stages even without declared prerequisites.
        let fresh = std::mem::take(&mut prefix.discovered.fresh);
        front.wait(fresh, &mut partitions);
        for partition in partitions {
            front.place(partition);
        }
        let chosen = front.choose(ranked);
        prefix.visits += std::mem::take(&mut front.visits);
        // The first pending rank waits for nothing, and it is not held.
        chosen.ok_or(Error::Corrupt("no ranked root may run"))
    }
}
