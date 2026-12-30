//! Canonical publication of settled nodes and their row and index changes.
use std::collections::BTreeSet;

use worth_signal::NodeId;

use super::{fence_reads, materialize, DerivedReport, Error, Pending, Stages, Target, Tx};

use crate::rows::{RowChange, RowSpace};
use crate::schema::ProducerFailure;

pub(super) struct Publication<'a> {
    pub(super) tx: &'a mut Tx,
    pub(super) names: &'a mut Pending,
    pub(super) targets: &'a mut BTreeSet<Target>,
    pub(super) report: &'a mut DerivedReport,
    pub(super) clock: u64,
}

impl Publication<'_> {
    pub(super) fn publish(
        &mut self,
        stages: &mut Stages<'_>,
        mut touched: Vec<NodeId>,
        cutoffs: &[NodeId],
        refusals: Option<&mut Vec<Target>>,
    ) -> Result<bool, Error> {
        let state = &mut stages.state;
        let schema = &self.tx.schema;
        let demand = &stages.materialized.1;
        let retry = state.expand(schema, demand, &touched)?;
        // Equality stops propagation only once the answer has all its
        // suppliers. A discarded cold read cannot also claim a cutoff.
        let accepted = cutoffs
            .iter()
            .filter(|node| retry.as_ref().is_none_or(|set| !set.contains(node)));
        self.report.cut_off += worth_id::usize_to_u64(accepted.count());
        if let Some(retry) = &retry {
            stages.attempt.rerun(state, retry.iter());
            return Ok(false);
        }
        // Hydrate the entire attempt first. A refused read can be
        // missing a cold binding or a posting from a successful peer.
        if let Some(deferred) = refusals {
            touched.retain(|&node| {
                if let Ok(Some(Err(ProducerFailure::Refused(_)))) = state.graph.peek(node)
                    && let Some(target) = state.target_of(node)
                {
                    deferred.push(target);
                    return false;
                }
                true
            });
        }
        for woken in state.wake_readers_of(touched.iter().copied()) {
            if let Some(node) =
                state.declare_for_phase(schema, &stages.materialized.1, woken, stages.observes)?
            {
                stages.ready_entered.push(node);
            }
        }
        fence_reads(self.tx, state, &touched)?;
        // Reconcile even equal results against a rebased or replayed head.

        for node in touched.iter().copied() {
            if let Some(target) = state.target_of(node) {
                state.touch(target);
                self.targets.insert(target);
            }
        }
        let mut spawned = Some(Vec::new());
        let (retired, used_phase) = stages.state.reconcile_children(
            &self.tx.schema,
            &stages.materialized.1,
            &touched,
            &mut spawned,
            crate::rows::phase_stamp(self.clock, stages.phase),
        )?;
        if let Some(nodes) = spawned {
            stages.ready_entered.extend(nodes);
        }
        if used_phase {
            self.report.phases += 1;
            stages.phase = next_phase(stages.phase)?;
        }
        let canonical = stages.attempt.canonical();
        stages.advance(self.tx, |tx, s| {
            let schema = tx.schema.clone();
            let mut retracted_by_decl = std::collections::BTreeMap::<u32, u64>::new();
            for row in &retired {
                let declared = schema.numbered(row.decl)?;
                if crate::commit::emissions::witnessed::retire_emitted(
                    tx,
                    declared,
                    row.subject,
                    &row.local,
                    &row.fields,
                    self.names,
                )? {
                    *retracted_by_decl.entry(row.decl).or_default() += 1;
                }
            }
            if canonical {
                for (decl, count) in retracted_by_decl {
                    if let Some(hook) = &schema.numbered(decl)?.on_retract {
                        hook(count);
                    }
                }
            }
            materialize(tx, &mut s.state, &touched, self.names, canonical, s.work)
        })?;
        Ok(true)
    }
}

pub(super) fn next_phase(phase: u16) -> Result<u16, Error> {
    phase
        .checked_add(1)
        .filter(|p| *p != crate::rows::REPOINTED)
        .ok_or(Error::Schema("too many emission levels"))
}

pub(super) fn phase_rows(
    base: &RowSpace,
    changes: &[RowChange],
    clock: u64,
) -> Result<RowSpace, Error> {
    let mut rows = base.clone();
    rows.apply_phased(changes, clock)?;
    Ok(rows)
}
