//! Canonical publication and unindexed settlement passes.
use std::collections::{BTreeMap, BTreeSet};

use worth_exec::Work;
use worth_id::{EntityId, SchemaAspectId};
use worth_signal::NodeId;

use super::{fence_reads, materialize, DerivedReport, Error, Pending, Stages, Target, Tx};
use crate::derived::{signal, DerivedState};
use crate::indexes::IndexSet;
use crate::rows::{RowChange, RowSpace};
use crate::schema::{ProducerFailure, Schema};

pub(super) fn staged(indexes: &Option<IndexSet>) -> Result<&IndexSet, Error> {
    indexes
        .as_ref()
        .ok_or(Error::Corrupt("missing staged indexes"))
}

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
        changed: Vec<NodeId>,
        refusals: Option<&mut Vec<Target>>,
    ) -> Result<bool, Error> {
        let state = &mut stages.state;
        let schema = &self.tx.schema;
        if stages.indexes.is_some() {
            if state.expand(
                schema,
                (!stages.private).then_some(stages.materialized.0.as_slice()),
                stages.entered.is_some().then_some(&stages.materialized.1),
                &touched,
                self.clock,
                stages.observes,
            )? {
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
                if let Some(node) = state.declare_for_phase(
                    schema,
                    &stages.materialized.1,
                    woken,
                    stages.observes,
                )? {
                    if let Some(delta) = &mut stages.entered {
                        delta.push(node);
                    }
                    stages.ready_entered.push(node);
                }
            }
        }
        fence_reads(self.tx, state, &touched)?;
        // Reconcile even equal results against a rebased or replayed head.
        touched.extend(changed);
        if stages.entered.is_none() {
            touched.sort_unstable();
            touched.dedup();
        }
        for node in touched.iter().copied() {
            if let Some(target) = state.target_of(node) {
                state.touch(target);
                state.crossed_targets.remove(&target);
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
            if let Some(delta) = &mut stages.entered {
                delta.extend_from_slice(&nodes);
            }
            stages.ready_entered.extend(nodes);
        }
        if used_phase {
            stages.phase = next_phase(stages.phase)?;
        }
        let canonical = stages.canonical;
        let advanced = stages.advance(self.tx, |tx, s| {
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
            materialize(tx, &mut s.state, &touched, self.names, canonical)
        })?;
        // A reader this wave woke, or declared, waits for the names it planned.
        stages
            .state
            .hold_unnamed(&self.tx.schema, self.names.unnamed())?;
        Ok(advanced || stages.indexes.is_some())
    }
}

pub(super) fn settle_passes(
    state: &mut DerivedState,
    schema: &Schema,
    (authored, changes, clock): (&RowSpace, &[RowChange], u64),
    work: &Work,
    observes: &dyn Fn(EntityId, SchemaAspectId) -> Result<bool, Error>,
    (report, canonical): (&mut DerivedReport, bool),
) -> Result<(Vec<NodeId>, Vec<NodeId>), Error> {
    let (mut touched, mut changed) = (Vec::new(), Vec::new());
    loop {
        let unsettled = state.unsettled();
        let mut waves = state.adopt_rehearsed(&unsettled, authored, work)?;
        let settled = state
            .graph
            .settle_eager(work)
            .map_err(|error| refusal(state, schema, error))?;
        if state.expand(schema, Some(changes), None, &unsettled, clock, observes)? {
            touched.clear();
            changed.clear();
            continue;
        }
        waves.push(settled);
        // However many waves reused an answer, it is one pass over the graph.
        report.phases += 1;
        report.settlement_waves += 1;
        report.max_in_flight = report.max_in_flight.max(1);
        touched.extend(unsettled);
        let mut woken = BTreeMap::new();
        for settled in waves {
            state.record_settlement(&settled, report, canonical);
            woken.extend(state.wake_readers_of(settled.changed().iter().copied()));
            changed.extend_from_slice(settled.changed());
        }
        if woken.is_empty() {
            return Ok((touched, changed));
        }
        for target in woken {
            state.declare_for_phase(schema, authored, target, observes)?;
        }
    }
}

fn refusal(state: &DerivedState, schema: &Schema, error: worth_signal::StoreFault<Error>) -> Error {
    if let worth_signal::StoreFault::Domain(worth_signal::Error::Cycle { node }) = error
        && let Some(Target(decl, entity, _)) = state.target_of(node)
        && let Ok(declared) = schema.numbered(decl)
    {
        return Error::DerivedCycle {
            entity,
            output: declared.output,
        };
    }
    signal(error)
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
