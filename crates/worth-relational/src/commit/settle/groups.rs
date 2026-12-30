//! Collect stage deltas once. Membership follows the same predecessor
//! masks and unresolved name pools as the ready frontier.
use super::{OrderedReady, Pending, Stages, Tx};
use crate::Error;
use std::collections::{BTreeMap, BTreeSet};
use worth_id::{EntityId, SchemaAspectId};

#[derive(Default)]
pub(super) struct Groups {
    seen: usize,
    pending: BTreeMap<SchemaAspectId, BTreeSet<EntityId>>,
}

impl Groups {
    pub(super) fn close(
        &mut self,
        tx: &mut Tx,
        stages: &mut Stages<'_>,
        ready: &OrderedReady,
        names: &mut Pending,
    ) -> Result<bool, Error> {
        let schema = tx.schema.clone();
        let mut donors = crate::schema::GroupSet::default();
        for output in names.unfinished() {
            if let Some((_, d)) = schema.producer(output) {
                donors.insert(d.group);
            }
        }
        for (_, g) in schema.groups() {
            for change in stages.materialized.0.iter().skip(self.seen) {
                if g.relevant(change.key)
                    && change.before.as_ref().map(|b| b.cell()) != change.after.as_ref()
                {
                    self.pending
                        .entry(g.output)
                        .or_default()
                        .insert(change.key.entity());
                }
            }
        }
        self.seen = stages.materialized.0.len();
        let mut writers = ready.busy.clone();
        for (d, g) in schema.groups() {
            if self.pending.contains_key(&g.output) {
                writers.insert(d.group);
            }
        }
        for (d, g) in schema.groups() {
            if self.pending.contains_key(&g.output)
                && crate::kernel::group_ready(
                    !schema.opens(d.group, &writers),
                    !schema.opens(d.group, &donors),
                )
                && let Some(members) = self.pending.remove(&g.output)
            {
                stages.advance(tx, |tx, s| {
                    crate::commit::emissions::groups::close(
                        tx,
                        g,
                        members,
                        names,
                        s.attempt.canonical(),
                    )
                })?;
                return Ok(true);
            }
        }
        Ok(false)
    }
    pub(super) fn finished(&self, stages: &Stages<'_>) -> bool {
        self.pending.is_empty() && self.seen == stages.materialized.0.len()
    }
}
