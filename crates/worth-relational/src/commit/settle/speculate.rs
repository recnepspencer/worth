//! Undeclared-footprint concurrent ranked settlement routed through
//! [`worth_exec::Work::speculate_ordered_waves`].
mod stage;

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::Mutex;

use worth_exec::{scratch_work, Work};

use self::stage::{
    accept_stage, capture_stage, next_private_stage, stage_conflicts, translate_stage, wave_writes,
    SpecChain, WaveWrites,
};
use super::publish::{staged, Publication};
use super::ready::OrderedReady;
use super::Stages;
use crate::constraints::preview_sees;
use crate::derived::wave::{OrderKey, Visible};
use crate::derived::{DerivedReport, DerivedState};
use crate::indexes::IndexSet;
use crate::rows::RowSpace;
use crate::schema::{Order, Schema};
use crate::Error;

#[derive(Clone)]
struct WaveState {
    derived: DerivedState,
    rows: RowSpace,
    indexes: IndexSet,
    phase: u16,
    phases: Vec<WaveWrites>,
    /// The frontier this wave starts from, which each chain forks.
    ready: OrderedReady,
    preempted: bool,
    stopped: bool,
}

struct EvalContext<'a> {
    snap: &'a Mutex<(super::Tx, super::Pending)>,
    schema: &'a Schema,
    clock: u64,
    attempted: &'a AtomicUsize,
    visits: &'a AtomicU64,
    observes:
        &'a (dyn Fn(worth_id::EntityId, worth_id::SchemaAspectId) -> Result<bool, Error> + Sync),
}

struct ApplyCtx<'a> {
    ready: &'a mut OrderedReady,
    work: &'a Work,
    preview: Option<&'a Visible<'a>>,
    canonical: bool,
    first_blocked: bool,
    applied_any: bool,
}

impl Publication<'_> {
    pub(super) fn speculate_undeclared(
        &mut self,
        stages: &mut Stages<'_>,
        ready: &mut OrderedReady,
        work: &Work,
        window: Vec<OrderKey>,
        preview: Option<&Visible<'_>>,
    ) -> Result<bool, Error> {
        self.report.settlement_waves += 1;
        self.report.max_in_flight = self.report.max_in_flight.max(window.len());
        let base_wave = WaveState {
            derived: stages.state.clone(),
            rows: stages.materialized.1.clone(),
            indexes: staged(&stages.indexes)?.clone(),
            phase: stages.phase,
            phases: Vec::new(),
            ready: ready.clone(),
            preempted: false,
            stopped: false,
        };
        let snap = Mutex::new((
            self.tx.settlement_overlay(&stages.materialized.1)?,
            self.names.clone(),
        ));
        let schema = self.tx.schema.clone();
        let (attempted, visits) = (AtomicUsize::new(0), AtomicU64::new(0));
        let eval_ctx = EvalContext {
            snap: &snap,
            schema: &schema,
            clock: self.clock,
            attempted: &attempted,
            visits: &visits,
            observes: stages.observes,
        };
        let mut apply_ctx = ApplyCtx {
            ready,
            work,
            preview,
            canonical: stages.canonical,
            first_blocked: false,
            applied_any: false,
        };

        let final_wave = work.speculate_ordered_waves(
            &base_wave,
            &window,
            |_, _| true,
            |piece, wave, order| evaluate_chain(piece, wave, *order, &eval_ctx),
            stage_conflicts,
            |wave, (), chain| {
                if wave.stopped || (chain.stages.is_empty() && apply_ctx.applied_any) {
                    wave.stopped = true;
                    return Ok(WaveWrites::default());
                }
                stages.state = wave.derived.clone();
                stages.materialized.1 = wave.rows.clone();
                stages.indexes = Some(wave.indexes.clone());
                stages.phase = wave.phase;
                let (writes, multi) = self.apply_chain(
                    stages,
                    chain,
                    (&wave.phases, wave.preempted),
                    &mut apply_ctx,
                )?;
                wave.derived = stages.state.clone();
                wave.rows = stages.materialized.1.clone();
                wave.indexes = staged(&stages.indexes)?.clone();
                wave.phase = stages.phase;
                wave.ready = apply_ctx.ready.clone();
                wave.preempted |= multi;
                wave.phases.push(writes.clone());
                let next_overlay = self.tx.settlement_overlay(&stages.materialized.1)?;
                let mut guard = snap
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                *guard = (next_overlay, self.names.clone());
                drop(guard);
                Ok(writes)
            },
        )?;
        self.report.speculated_attempted += attempted.into_inner();
        apply_ctx.ready.visits += visits.into_inner();
        stages.state = final_wave.derived;
        stages.materialized.1 = final_wave.rows;
        stages.indexes = Some(final_wave.indexes);
        stages.phase = final_wave.phase;
        Ok(apply_ctx.first_blocked && !apply_ctx.applied_any)
    }

    fn apply_chain(
        &mut self,
        stages: &mut Stages<'_>,
        chain: SpecChain,
        (outside_phases, preempted): (&[WaveWrites], bool),
        ctx: &mut ApplyCtx<'_>,
    ) -> Result<(WaveWrites, bool), Error> {
        let start_len = stages.materialized.0.len();
        let before_rows = stages.materialized.1.clone();
        let schema = self.tx.schema.clone();
        let mut spec_by_order: std::collections::BTreeMap<OrderKey, stage::SpecStage> = chain
            .stages
            .into_iter()
            .map(|stage| (stage.order, stage))
            .collect();
        let mut local_phases: Vec<WaveWrites> = outside_phases.to_vec();
        let mut chain_base_len = start_len;
        let mut intact = true;
        let mut stages_run = 0_usize;

        while let Some((order, nodes)) =
            ctx.ready
                .next_for_rank(&stages.state, &schema, chain.rank)?
        {
            let stage_before = stages.materialized.1.clone();
            let stage_start = stages.materialized.0.len();
            let roots = (&stages.materialized.1, staged(&stages.indexes)?);
            let (settled_nodes, reused) =
                if intact && let Some(mut spec) = spec_by_order.remove(&order) {
                    let private_actual = stages
                        .materialized
                        .0
                        .get(chain_base_len..)
                        .unwrap_or_default();
                    let private_orig = std::mem::take(&mut spec.private);
                    let translated = private_orig.len() == private_actual.len()
                        && translate_stage(&mut spec, &private_orig, private_actual, self.clock);
                    if translated {
                        let since = local_phases.get(spec.base_phases..).unwrap_or_default();
                        let (accepted, ok) = accept_stage(
                            &mut stages.state,
                            &nodes,
                            roots,
                            (spec, since),
                            (ctx.work, self.report, ctx.canonical),
                        )?;
                        if ok {
                            self.report.speculated_accepted += 1;
                            if preempted {
                                self.report.retained_across_rescan += 1;
                            }
                        } else {
                            intact = false;
                            self.report.settlement_waves += 1;
                        }
                        (accepted, ok)
                    } else {
                        intact = false;
                        let (accepted, _) = stages.state.settle_bucket(
                            &nodes,
                            roots,
                            ctx.work,
                            self.report,
                            ctx.canonical,
                            None,
                        )?;
                        (accepted, false)
                    }
                } else {
                    if order.0 == 1 && order.1 == chain.rank {
                        intact = false;
                    }
                    let (accepted, _) = stages.state.settle_bucket(
                        &nodes,
                        roots,
                        ctx.work,
                        self.report,
                        ctx.canonical,
                        None,
                    )?;
                    (accepted, false)
                };
            if settled_nodes.is_empty() {
                if order == chain.first_order {
                    ctx.first_blocked = true;
                }
                break;
            }
            stages_run += 1;
            ctx.applied_any = true;
            if !self.publish(stages, settled_nodes, Vec::new(), None)? {
                stages.reseed(ctx.ready, &schema, ctx.preview)?;
                break;
            }
            ctx.ready.leave(&stages.state, &nodes);
            stages.ingest_ready(ctx.ready, &schema, ctx.preview)?;
            if !reused && order.0 == 1 && order.1 == chain.rank {
                chain_base_len = stages.materialized.0.len();
            }
            if stage_start < stages.materialized.0.len() && order.0 != 1 {
                let stage_changes = stages.materialized.0.get(stage_start..).unwrap_or_default();
                local_phases.push(wave_writes(
                    &schema,
                    &stages.state,
                    (&stage_before, &stages.materialized.1),
                    stage_changes,
                )?);
            }
        }
        let all_changes = stages.materialized.0.get(start_len..).unwrap_or_default();
        Ok((
            wave_writes(
                &schema,
                &stages.state,
                (&before_rows, &stages.materialized.1),
                all_changes,
            )?,
            stages_run > 1,
        ))
    }
}

/// `None` where a guess passed the scratch budget: it proves nothing about the
/// request, whose own settlement then runs the producer and pays for it. A
/// cancelled request still ends here.
fn within_scratch<T>(scratch: &Work, guess: Result<T, Error>) -> Result<Option<T>, Error> {
    match guess {
        Err(Error::Exec(_)) if scratch.exceeded().is_some() => {
            scratch.checkpoint()?;
            Ok(None)
        }
        guess => guess.map(Some),
    }
}

fn evaluate_chain(
    piece: &Work,
    base: &WaveState,
    first_order: OrderKey,
    ctx: &EvalContext<'_>,
) -> Result<((), SpecChain), Error> {
    let local = scratch_work(piece);
    let (mut overlay, mut names) = {
        let guard = ctx
            .snap
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        (guard.0.settlement_overlay(&base.rows)?, guard.1.clone())
    };
    // The private frontier withholds what the canonical one does.
    let previewer = overlay.previewer.clone();
    let sees = |root| preview_sees(previewer.as_ref(), root);
    let preview: Option<&Visible<'_>> = previewer.is_some().then_some(&sees);
    let mut targets = BTreeSet::new();
    let mut report = DerivedReport::default();
    let mut publication = Publication {
        tx: &mut overlay,
        names: &mut names,
        targets: &mut targets,
        report: &mut report,
        clock: ctx.clock,
    };
    let mut stages = Stages {
        entered: None,
        ready_entered: Vec::new(),
        moved: Vec::new(),
        reseeded: false,
        projected: Default::default(),
        private: true,
        canonical: false,
        state: base.derived.clone(),
        indexes: Some(base.indexes.clone()),
        materialized: (Default::default(), base.rows.clone()),
        phase: base.phase,
        observes: ctx.observes,
    };
    let mut ready = base.ready.clone();
    ready.visits = 0;
    let mut chain = SpecChain {
        rank: first_order.1,
        first_order,
        stages: Vec::new(),
    };

    let max_stage = ctx
        .schema
        .derived()
        .iter()
        .filter_map(|d| match d.order() {
            Order::Ranked { stage, .. } => Some(stage),
            Order::Unranked | Order::Index(_) => None,
        })
        .max()
        .unwrap_or(0);

    // An earlier chain of the window may have replaced the graph since the
    // window was chosen, so only this wave's own frontier names its nodes.
    let mut next = ready
        .next_ready(&stages.state, ctx.schema, first_order)?
        .filter(|(order, _)| *order == first_order);
    while let Some((order, nodes)) = next.take() {
        piece.checkpoint()?;
        let roots = (&stages.materialized.1, staged(&stages.indexes)?);
        let published_nodes = if order.0 == 0 {
            let settled = (stages.state).settle_bucket(
                &nodes,
                roots,
                &local,
                publication.report,
                false,
                None,
            );
            let Some((accepted, _)) = within_scratch(&local, settled)? else {
                break;
            };
            accepted
        } else {
            ctx.attempted.fetch_add(1, Ordering::Relaxed);
            let captured = capture_stage(
                &mut stages.state,
                (order, &nodes),
                roots,
                (&base.derived, base.phases.len(), &stages.materialized.0),
                &local,
            );
            let Some(spec) = within_scratch(&local, captured)?.flatten() else {
                break;
            };
            chain.stages.push(spec);
            if order.2 >= max_stage {
                break;
            }
            nodes.clone()
        };
        if published_nodes.is_empty()
            || !publication.publish(&mut stages, published_nodes, Vec::new(), None)?
        {
            break;
        }
        ready.leave(&stages.state, &nodes);
        stages.ingest_ready(&mut ready, ctx.schema, preview)?;
        let states = (&stages.state, &base.derived);
        next = next_private_stage(&mut ready, states, ctx.schema, chain.rank)?;
    }
    ctx.visits.fetch_add(ready.visits, Ordering::Relaxed);
    Ok(((), chain))
}
