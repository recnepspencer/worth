//! Settle against the paged branch head using the unified footprint-DAG and
//! incremental ordered ready set. Each emission phase can declare subjects and
//! reach new readers. All phases stay private until the transaction passes the
//! writer fence.

mod dag;
mod materialize;
mod names;
mod publish;
mod reads;
mod ready;
mod speculate;
mod wakes;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use worth_exec::{budget_of, issue_root_work, uncancellable_token, ExecutionRequestPolicy, Work};
use worth_id::{EntityId, SchemaAspectId};
use worth_signal::NodeId;

use self::publish::{next_phase, phase_rows, settle_passes, Publication};
use self::reads::fence_reads;
use self::ready::{NextStage, OrderedReady};
use super::emissions::{claims, prepare_children, Pending};
use super::tx::Tx;
use crate::constraints::Observation;
use crate::derived::{commit_phase, DerivedReport, DerivedState, Target};
use crate::indexes::IndexSet;
use crate::rows::{phase_stamp, ReadSet, RowChange, RowSpace, AUTHORED, OUTPUTS};
use crate::schema::Schema;
use crate::Error;
use materialize::materialize;

/// Settled head graph, work report and targets of one transaction.
pub(super) struct Settlement {
    pub(super) state: DerivedState,
    pub(super) report: DerivedReport,
    pub(super) targets: BTreeSet<Target>,
    pub(super) materialized: (Arc<Vec<RowChange>>, RowSpace, Option<IndexSet>),
    /// What each terminal producer read of the opening head.
    pub(super) opening: BTreeMap<Target, ReadSet>,
}

/// Serial work sharing `parent`'s remaining budget for a speculative worker.
pub(super) fn scratch_work(parent: &Work) -> Work {
    issue_root_work(
        ExecutionRequestPolicy::Serial,
        budget_of(parent),
        uncancellable_token(),
    )
}

/// Settle derived outputs privately. Return `None` for an empty schema
/// or when neither landed lineage nor changed inputs need settlement.
/// Long outputs remain references until sealing.
pub(super) fn settle_derived(tx: &mut Tx, work: &Work) -> Result<Option<Settlement>, Error> {
    settle(tx, work, true)
}

fn settle(tx: &mut Tx, work: &Work, canonical: bool) -> Result<Option<Settlement>, Error> {
    tx.refresh_written_gates()?;
    let schema = tx.schema.clone();
    if schema.derived().is_empty() {
        return Ok(None);
    }
    let changes = tx.rows.changes()?;
    let incoming = tx.standing_slots()?;
    let heads = &tx.base.derived;
    // Names a landed draft consumed settle even where no row of it is new.
    if incoming.is_none()
        && !tx.imported.consumes()
        && (changes.is_empty()
            || heads.unaffected(&schema, tx.branch, tx.reference.head, &changes)?)
    {
        tx.detach_unplaced()?;
        tx.require_handovers()?;
        return Ok(None);
    }
    let changes = if crate::naming::verify_gates(&schema, &mut tx.rows)? {
        tx.rows.changes()?
    } else {
        changes
    };
    let base = tx.rows.base().clone();
    let clock = tx.commit_clock()?;
    let authored = phase_rows(&base, &changes, clock)?;
    let writers = incoming
        .as_ref()
        .map(|i| i.writers(&schema))
        .unwrap_or_default();
    let mut state = tx.base.derived.scratch(tx.branch).for_changes(
        &schema,
        tx.branch,
        tx.reference.head,
        (&base, &authored),
        &changes,
        &writers,
    )?;
    if let Some(earlier) = &tx.rehearsal {
        earlier.offer(&mut state, &authored)?;
    }
    let mut opening = BTreeMap::new();
    state.offer_opening((&base, &authored), &changes)?;
    let previewer = tx.previewer.clone();
    let canonical = canonical && previewer.is_none();
    let observes = |entity, field| match &previewer {
        Some(sees) => sees(entity, Observation::Field(field, None)),
        None => Ok(true),
    };
    let mut targets = BTreeSet::new();
    let mut report = DerivedReport::default();
    let mut indexes = schema.staged_indexes().then(|| tx.indexes.clone());
    if let Some(roots) = &mut indexes {
        roots.advance_stage(&schema, &authored, changes.iter())?;
    }
    let mut stages = Stages {
        entered: None,
        ready_entered: Vec::new(),
        moved: Vec::new(),
        reseeded: false,
        projected: Default::default(),
        private: false,
        canonical,
        state,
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
            prepare_children(
                tx,
                (&s.materialized.0, &s.materialized.1),
                &s.state,
                &mut names,
            )
        })?;
    }
    let mut wakes = wakes::Wakes::new(levels);
    let mut first_blocked = false;
    let mut prefix = dag::Prefix::default();
    let mut ready = OrderedReady::new();
    let sees = |root| crate::constraints::preview_sees(previewer.as_ref(), root);
    let preview: Option<&crate::derived::wave::Visible<'_>> = previewer.is_some().then_some(&sees);
    if stages.indexes.is_some() {
        stages.reseed(&mut ready, &schema, preview)?;
    }

    loop {
        let mut publication = Publication {
            tx,
            names: &mut names,
            targets: &mut targets,
            report: &mut report,
            clock,
        };
        let mut woke = false;
        if let Some(roots) = &stages.indexes {
            use crate::derived::wave::Dispatch;
            let unnamed = publication.names.unnamed();
            let held = ready.hold_after(&mut stages.state, &schema, unnamed)?;
            let dispatch = if canonical {
                Dispatch::Commit
            } else {
                Dispatch::Preview(preview)
            };
            let parents = crate::schema::Parents::new(&base, incoming.as_ref());
            let stage = ready.next_stage(
                &mut stages.state,
                &schema,
                (&stages.materialized.1, roots, &parents),
                work,
                publication.report,
                (std::mem::take(&mut first_blocked), dispatch),
            )?;
            for (node, opened) in parents.into_seen() {
                publication.tx.rows.adopt(opened.reads.clone());
                match stages.state.target_of(node) {
                    Some(target) if opened.reads.unread() || !opened.whole => {
                        opening.remove(&target);
                    }
                    Some(target) => drop(opening.insert(target, opened.reads)),
                    None => {}
                }
            }
            match stage {
                NextStage::Idle if held => {
                    stages.settle_boundary(tx, (&schema, preview), &mut names, &mut wakes)?;
                    stages.ingest_ready(&mut ready, &schema, preview)?;
                    woke = true;
                }
                NextStage::Idle | NextStage::Withheld => {}
                NextStage::Settled(nodes) => {
                    let advanced =
                        publication.publish(&mut stages, nodes.clone(), Vec::new(), None)?;
                    if !advanced {
                        stages.reseed(&mut ready, &schema, preview)?;
                        continue;
                    }
                    ready.leave(&stages.state, &nodes);
                    stages.ingest_ready(&mut ready, &schema, preview)?;
                }
                NextStage::Dag(nodes) => {
                    publication.dag(&mut stages, (nodes, &mut ready), work, &mut prefix)?;
                    stages.ingest_ready(&mut ready, &schema, preview)?;
                }
                NextStage::Speculate(window) => {
                    first_blocked = publication.speculate_undeclared(
                        &mut stages,
                        &mut ready,
                        work,
                        window,
                        preview,
                    )?;
                    if !ready.is_empty() || stages.state.has_unsettled() {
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
                (publication.report, canonical),
            )?;
            let advanced = publication.publish(&mut stages, nodes, changed, None)?;
            if !advanced && stages.state.has_unsettled() {
                continue;
            }
        }
        let has_pending = if stages.indexes.is_some() {
            !ready.is_empty()
        } else {
            stages.pending(tx)?
        };
        if !has_pending {
            match stages.settle_last(tx, &mut names, &mut wakes)? {
                None => break,
                Some(settled) => {
                    woke |= settled;
                    if stages.indexes.is_some() {
                        stages.ingest_ready(&mut ready, &schema, preview)?;
                    }
                }
            }
        }
        // Settled names may wake the same readers only boundedly often.
        if woke || stages.indexes.is_none() {
            wakes.pass(&stages.state)?;
        }
    }
    stages.state.release_hold();
    tx.require_handovers()?;
    stages.materialized.0 = tx.rows.changes()?;
    if levels != 0 && !schema.unique().is_empty() {
        stages.advance(tx, |tx, s| claims(tx, &s.materialized.0))?;
        stages.materialized.0 = tx.rows.changes()?;
    }
    report.speculated_rejected = report
        .speculated_attempted
        .saturating_sub(report.speculated_accepted);
    report.footprint_updates += stages.finish_footprints(tx)?;
    let scans = stages.state.footprints.take_directory_scans();
    report.footprint_directory_scans += scans;
    if canonical {
        schema.record_directory_scans(scans);
    }
    report.rank_lookups = ready.rank_lookups;
    // The one scheduler also looks at rows the writer may not see.
    if !schema.has_witnessed_rows() {
        report.scheduler_visits = ready.visits;
        report.seed_visits = stages.state.seed_visits();
    }
    report.loaded_targets = stages.state.loaded_targets();
    Ok(Some(Settlement {
        state: stages.state,
        report,
        targets,
        materialized: (stages.materialized.0, stages.materialized.1, stages.indexes),
        opening,
    }))
}

/// The settling graph and the rows every finished stage has shown it.
struct Stages<'a> {
    entered: Option<Vec<NodeId>>,
    ready_entered: Vec<NodeId>,
    /// Emitted rows whose rank may have changed with their provenance.
    moved: Vec<EntityId>,
    reseeded: bool,
    projected: crate::derived::wave::Projections,
    /// A worker writes only its own phases and stops at a cold miss.
    private: bool,
    canonical: bool,
    state: DerivedState,
    indexes: Option<crate::indexes::IndexSet>,
    materialized: (Arc<Vec<RowChange>>, RowSpace),
    phase: u16,
    observes: &'a (dyn Fn(EntityId, SchemaAspectId) -> Result<bool, Error> + Sync),
}

impl Stages<'_> {
    fn open(&mut self, tx: &mut Tx, base: &RowSpace, clock: u64) -> Result<(), Error> {
        let (changes, head) = &self.materialized;
        let mut mark = |phase, before: &RowSpace, rows: &RowSpace, edits: &[RowChange]| {
            let named: Vec<_> = edits.iter().collect();
            let (_, refreshed) = commit_phase(
                &mut self.state,
                &tx.schema,
                (before, rows),
                &named,
                phase_stamp(clock, phase),
                self.observes,
                self.canonical,
            )?;
            fence_reads(tx, &self.state, &refreshed)
        };
        if changes.iter().all(|c| c.phase == AUTHORED) {
            return mark(AUTHORED, base, head, changes);
        }
        let mut phases = std::collections::BTreeMap::new();
        for change in changes.iter() {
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
        write: impl FnOnce(&mut Tx, &mut Self) -> Result<(), Error>,
    ) -> Result<bool, Error> {
        tx.rows.begin_stage();
        tx.rows.enter_phase(self.phase);
        let result = write(tx, self).and_then(|()| tx.refresh_stage_gates());
        tx.rows.enter_phase(AUTHORED);
        result?;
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
        self.reseeded |= self.state.admit_outputs(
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
            self.canonical,
        )?;
        if let Some(delta) = &mut self.entered {
            delta.extend_from_slice(&entered);
        }
        self.ready_entered.extend(entered);
        self.note_moved(&outputs);
        fence_reads(tx, &self.state, &refreshed)?;
        if let Some(roots) = &mut self.indexes {
            roots.advance_stage(&tx.schema, &rows, outputs.iter())?;
        }
        Arc::make_mut(&mut self.materialized.0).extend(outputs);
        self.materialized.1 = rows;
        self.phase = next_phase(self.phase)?;
        Ok(true)
    }
}

/// Settles `tx`'s derived outputs exactly as its seal will, storing no
/// blob: a merge preview judges the outputs its merge commit would land,
/// and the unique claims they move. `tx` keeps what it worked out as its
/// [rehearsal](Tx::rehearsal).
pub fn settle_unsealed(tx: &mut Tx, workers: ExecutionRequestPolicy) -> Result<(), Error> {
    tx.retire_unwitnessed()?;
    let work = issue_root_work(workers, tx.budget, uncancellable_token());
    if let Some(settlement) = settle(tx, &work, false)? {
        tx.rehearsed(settlement);
    }
    Ok(())
}
