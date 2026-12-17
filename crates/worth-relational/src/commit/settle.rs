//! Settle against the live head or its affected checkpoint targets.
//! Each emission phase can declare subjects and reach new readers.
//! All phases stay private until the transaction passes the writer fence.

mod dag;
mod materialize;
mod ranked;
mod reads;
mod wakes;
use crate::constraints::Observation;
use crate::schema::Schema;
use materialize::materialize;
use ranked::Publication;

use std::collections::BTreeSet;

use worth_exec::{CancellationToken, ExecutionRequestPolicy, Work};
use worth_id::{EntityId, SchemaAspectId};
use worth_signal::NodeId;

use self::reads::fence_reads;
use super::emissions::{claims, prepare_children, Boundary, Pending};
use super::tx::Tx;
use crate::derived::wave::WakeCauses;
use crate::derived::{commit_phase, signal, DerivedReport, DerivedState, Target};
use crate::rows::{phase_stamp, RowChange, RowSpace, AUTHORED, OUTPUTS};
use crate::Error;

/// Settled head graph, work report and targets of one transaction.
pub(super) struct Settlement {
    pub(super) state: DerivedState,
    pub(super) report: DerivedReport,
    pub(super) targets: BTreeSet<Target>,
    pub(super) materialized: (Vec<RowChange>, RowSpace),
}

/// The settlement of a transaction's derived outputs; `None` when the
/// schema declares no output, or no landed lineage is left to settle and
/// the action wrote nothing or the cold head proves its outputs still hold.
/// Nothing is stored: a long output field is its reference until sealing.
pub(super) fn settle_derived(tx: &mut Tx, work: &Work) -> Result<Option<Settlement>, Error> {
    tx.refresh_written_gates()?;
    let schema = tx.schema.clone();
    if schema.derived().is_empty() {
        return Ok(None);
    }
    let changes = tx.rows.changes()?;
    let cold = &tx.base.derived;
    // Names a landed draft consumed settle even where no row of it is new.
    if !tx.imported.consumes()
        && (changes.is_empty()
            || cold.stays_cold(&schema, tx.branch, tx.reference.head, &changes)?)
    {
        tx.detach_unplaced()?;
        return Ok(None);
    }
    let changes = tx.verify_gates(changes)?;
    let base = tx.rows.base().clone();
    let clock = tx.commit_clock()?;
    let authored = phase_rows(&base, &changes, clock)?;
    let state = tx.base.derived.scratch(tx.branch).for_changes(
        &schema,
        tx.branch,
        tx.reference.head,
        (&base, &authored),
        &changes,
        &tx.base.pages,
    )?;
    let previewer = tx.previewer.clone();
    let observes = |entity, field| match &previewer {
        Some(sees) => sees(entity, Observation::Field(field, None)),
        None => Ok(true),
    };
    let causes = (work.policy().max_workers().get() > 1 && schema.staged_indexes())
        .then(WakeCauses::default);
    let mut targets = BTreeSet::new();
    let mut report = DerivedReport::default();
    let mut indexes = schema.staged_indexes().then(|| tx.indexes.clone());
    if let Some(roots) = &mut indexes {
        roots.advance_stage(&schema, &authored, changes.iter())?;
    }
    let mut stages = Stages {
        entered: None,
        projected: Default::default(),
        private: false,
        state,
        causes,
        indexes,
        materialized: (changes, authored),
        phase: OUTPUTS,
        observes: &observes,
    };
    stages.restore_footprints(tx)?;
    stages.open(tx, &base, clock)?;
    let mut names = Pending::default();
    let levels = schema.derived().iter().filter(|d| d.keyed()).count();
    if levels != 0 {
        stages.advance(tx, |tx, s| {
            prepare_children(tx, &s.materialized.0, &mut names)
        })?;
    }
    let mut wakes = wakes::Wakes::new(levels);
    let mut first_blocked = false;
    let mut cache = ranked::Cache::default();
    let mut prefix = dag::Prefix::default();
    loop {
        let mut publication = Publication {
            tx,
            names: &mut names,
            targets: &mut targets,
            report: &mut report,
            clock,
        };
        let before = cache.before(&stages);
        let mut woke = false;
        if let Some(roots) = &stages.indexes {
            use crate::derived::wave::{Dispatch, Stage, Visible};
            let sees = |root| crate::constraints::preview_sees(previewer.as_ref(), root);
            let preview: Option<&Visible<'_>> = previewer.is_some().then_some(&sees);
            let unnamed = publication.names.unnamed();
            let rows = &stages.materialized.1;
            let held = (stages.state).hold_after(&schema, unnamed, (rows, preview))?;
            let stage = stages.state.settle_stage(
                &schema,
                (&stages.materialized.1, roots),
                work,
                publication.report,
                (std::mem::take(&mut first_blocked), stages.causes.as_ref()),
                preview.map_or(Dispatch::Commit, Dispatch::Preview),
            )?;
            match stage {
                _ if held && stage.idle() => {
                    // The emitting stage is done: settle its names before
                    // any later stage reads them.
                    cache = ranked::Cache::default();
                    let boundary = names.boundary(&schema, &stages.state)?;
                    wakes.before(&stages.state, names.settles(&boundary));
                    stages.advance(tx, |tx, _| {
                        names.sweep(tx, &boundary)?;
                        tx.detach_unplaced()
                    })?;
                    stages.advance(tx, |tx, _| names.settle(tx, &boundary))?;
                    woke = true;
                }
                Stage::Withheld => {}
                Stage::Settled(nodes) => {
                    let advanced = publication.publish(&mut stages, nodes, Vec::new())?;
                    cache.record(before, &stages);
                    if !advanced {
                        cache = ranked::Cache::default();
                        continue;
                    }
                }
                Stage::Dag(nodes) => {
                    cache = ranked::Cache::default();
                    publication.dag(&mut stages, nodes, work, &mut prefix)?;
                }
                Stage::Ranked(window) => {
                    first_blocked = publication.ranked(&mut stages, work, &window, &mut cache)?;
                    if stages.state.has_unsettled() {
                        continue;
                    }
                }
            }
        } else {
            let (nodes, changed) = settle_passes(
                &mut stages.state,
                &schema,
                (&stages.materialized.1, &stages.materialized.0, clock),
                work,
                &observes,
                publication.report,
            )?;
            if !publication.publish(&mut stages, nodes, changed)? && stages.state.has_unsettled() {
                continue;
            }
        }
        if !stages.pending(tx)? {
            cache = ranked::Cache::default();
            wakes.before(&stages.state, names.unnamed().next().is_some());
            stages.advance(tx, |tx, _| {
                names.sweep(tx, &Boundary::default())?;
                tx.detach_unplaced()
            })?;
        }
        if !stages.pending(tx)? {
            stages.advance(tx, |tx, _| names.settle(tx, &Boundary::default()))?;
            if !stages.pending(tx)? {
                break;
            }
            woke = true;
        }
        // Settled names may wake the same readers only boundedly often.
        if woke || stages.indexes.is_none() {
            wakes.pass(&stages.state)?;
        }
    }
    stages.state.release_hold();
    stages.materialized.0 = tx.rows.changes()?;
    if levels != 0 && !schema.unique().is_empty() {
        stages.advance(tx, |tx, s| claims(tx, &s.materialized.0))?;
        stages.materialized.0 = tx.rows.changes()?;
    }
    report.speculated_rejected = report.speculated_attempted - report.speculated_accepted;
    report.footprint_updates += stages.finish_footprints(tx)?;
    report.loaded_targets = stages.state.loaded_targets();
    Ok(Some(Settlement {
        state: stages.state,
        report,
        targets,
        materialized: stages.materialized,
    }))
}

/// The settling graph and the rows every finished stage has shown it.
struct Stages<'a> {
    entered: Option<Vec<NodeId>>,
    projected: crate::derived::wave::Projections,
    /// A worker writes only its own phases and stops at a cold miss.
    private: bool,
    state: DerivedState,
    causes: Option<WakeCauses>,
    indexes: Option<crate::indexes::IndexSet>,
    materialized: (Vec<RowChange>, RowSpace),
    phase: u16,
    observes: &'a (dyn Fn(EntityId, SchemaAspectId) -> Result<bool, Error> + Sync),
}

impl Stages<'_> {
    /// Replay prior settlement outputs in stamp order before the next stage.
    /// The authored-only path shares the materialized root.
    fn open(&mut self, tx: &mut Tx, base: &RowSpace, clock: u64) -> Result<(), Error> {
        let (changes, head) = &self.materialized;
        let mut mark = |phase, before: &RowSpace, rows: &RowSpace, edits: &[RowChange]| {
            let (_, refreshed) = commit_phase(
                &mut self.state,
                &tx.schema,
                (before, rows),
                &edits.iter().collect::<Vec<_>>(),
                phase_stamp(clock, phase),
                self.observes,
                self.causes.as_mut(),
            )?;
            fence_reads(tx, &self.state, &refreshed)
        };
        if changes.iter().all(|c| c.phase == AUTHORED) {
            return mark(AUTHORED, base, head, changes);
        }
        let mut phases = std::collections::BTreeMap::new();
        for change in changes {
            phases
                .entry(change.phase)
                .or_insert_with(Vec::new)
                .push(change.clone());
        }
        let mut before = base.clone();
        for (phase, edits) in phases {
            let rows = phase_rows(&before, &edits, clock)?;
            mark(phase, &before, &rows, &edits)?;
            before = rows;
            self.phase = next_phase(phase)?;
        }
        Ok(())
    }

    /// Runs `write` as one stage and wakes its readers; answers if it wrote.
    fn advance(
        &mut self,
        tx: &mut Tx,
        write: impl FnOnce(&mut Tx, &Self) -> Result<(), Error>,
    ) -> Result<bool, Error> {
        tx.rows.begin_stage();
        tx.rows.enter_phase(self.phase);
        let result = write(tx, self).and_then(|()| tx.refresh_stage_gates());
        tx.rows.enter_phase(AUTHORED);
        result?;
        // Read only writes in this wave. A key previously written by the
        // transaction must retire its accepted image, not its opening image.
        let mut outputs = Vec::new();
        for key in tx.rows.end_stage().into_keys() {
            outputs.push(RowChange {
                key,
                before: self.materialized.1.get(&key)?,
                after: tx.rows.peek(&key)?,
                phase: self.phase,
            });
        }
        if outputs.is_empty() {
            return Ok(false);
        }
        let clock = tx.commit_clock()?;
        let rows = phase_rows(&self.materialized.1, &outputs, clock)?;
        let named: Vec<_> = outputs.iter().collect();
        self.state.admit_outputs(
            &tx.schema,
            (&self.materialized.1, &rows),
            (&self.materialized.0, &named),
            clock,
            self.observes,
        )?;
        let (entered, refreshed) = commit_phase(
            &mut self.state,
            &tx.schema,
            (&self.materialized.1, &rows),
            &named,
            phase_stamp(clock, self.phase),
            self.observes,
            self.causes.as_mut(),
        )?;
        if let Some(delta) = &mut self.entered {
            delta.extend(entered);
        }
        fence_reads(tx, &self.state, &refreshed)?;
        if let Some(roots) = &mut self.indexes {
            roots.advance_stage(&tx.schema, &rows, outputs.iter())?;
        }
        self.materialized.0.extend(outputs);
        self.materialized.1 = rows;
        self.phase = next_phase(self.phase)?;
        Ok(true)
    }
}

/// Settles `tx`'s derived outputs exactly as its seal will, storing no
/// blob: a merge preview judges the outputs its merge commit would land,
/// and the unique claims they move.
pub fn settle_unsealed(tx: &mut Tx, workers: ExecutionRequestPolicy) -> Result<(), Error> {
    let work = Work::new(workers, tx.budget, CancellationToken::never());
    settle_derived(tx, &work).map(drop)
}

/// Resolve any new dependencies discovered while settling before
/// fencing the final read sets and materializing their outputs.
fn settle_passes(
    state: &mut DerivedState,
    schema: &Schema,
    (authored, changes, clock): (&RowSpace, &[RowChange], u64),
    work: &Work,
    observes: &dyn Fn(EntityId, SchemaAspectId) -> Result<bool, Error>,
    report: &mut DerivedReport,
) -> Result<(Vec<NodeId>, Vec<NodeId>), Error> {
    let (mut touched, mut changed) = (Vec::new(), Vec::new());
    loop {
        let unsettled = state.unsettled();
        let settled = state
            .graph
            .settle_eager(work)
            .map_err(|error| refusal(state, schema, error))?;
        report.evaluated += settled.evaluated();
        report.cut_off += settled.cut_off();
        report.verified += settled.verified();
        report.range_checks += settled.range_checks();
        report.phases += 1;
        report.settlement_waves += 1;
        report.max_in_flight = report.max_in_flight.max(1);
        if state.expand(schema, Some(changes), None, &unsettled, clock, observes)? {
            continue;
        }
        let woken = state.wake_readers_of(settled.changed().iter().copied());
        touched.extend(unsettled);
        changed.extend_from_slice(settled.changed());
        if woken.is_empty() {
            return Ok((touched, changed));
        }
        for target in woken {
            state.declare_for_phase(schema, authored, target, observes)?;
        }
    }
}

/// The graph's refusal of a settlement as this crate's: a cycle names the
/// output that reads itself.
fn refusal(state: &DerivedState, schema: &Schema, error: worth_signal::Error<Error>) -> Error {
    if let worth_signal::Error::Cycle { node } = error
        && let Some((decl, entity)) = state.target_of(node)
        && let Ok(declared) = schema.numbered(decl)
    {
        return Error::DerivedCycle {
            entity,
            output: declared.output,
        };
    }
    signal(error)
}

fn next_phase(phase: u16) -> Result<u16, Error> {
    phase
        .checked_add(1)
        .filter(|p| *p != crate::rows::REPOINTED)
        .ok_or(Error::Schema("too many emission levels"))
}

/// The base rows with `changes` applied, each at its own phase.
fn phase_rows(base: &RowSpace, changes: &[RowChange], clock: u64) -> Result<RowSpace, Error> {
    let mut rows = base.clone();
    rows.apply_phased(changes, clock)?;
    Ok(rows)
}
