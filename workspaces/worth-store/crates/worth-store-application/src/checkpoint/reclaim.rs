//! Bounded physical reclamation, scheduled by every completed Home checkpoint.
//!
//! A checkpoint is the Home's maintenance boundary: the roots it selected no
//! longer read what branch retirement, history pruning, anchored replacement
//! or tail-page copies left behind. Store's verified planner decides what may
//! go (live readers, durable pins and leases, coverage and obligations); this
//! pass only bounds how much one checkpoint retires and stops early when the
//! caller's request is cancelled or past its deadline. Whatever stays protected
//! or unretired stays charged for the next checkpoint. Foreground commits
//! never run it.
//!
//! Each round first repacks a bounded number of sparse sealed segment
//! generations (live records move to fresh pages, the vacated pages leave
//! membership) and drains sparse arenas by a bounded number of extent copies;
//! the vacated generations, source ranges and any emptied arena become
//! displaced artifacts, and the round's reclaim passes retire them. The second
//! round admits an arena the first emptied, so its file leaves within one
//! checkpoint. [`schedule`] owns that budget and spends it in slices.
mod schedule;

use super::ApplicationHomeReclamationFailure as Failure;
use schedule::{ReclaimSchedule, Slice, SliceOutcome};
use std::time::Duration;
use worth_execution::{
    ExecutionInterruptionView, ExecutionRequest, MonotonicClock, WorkCeilingDenial,
};
use worth_store::physical_runtime::{
    PhysicalMutationDeadline, PhysicalReclaimBudget, PhysicalSealedPageRepackPass,
    PhysicalSealedRepackCandidate, PhysicalSealedRepackCeiling, PhysicalSealedRepackSelection,
    ServingPhysicalRuntime,
};

/// How long reclamation waits, across all its slices, for in-flight commits
/// to leave the writer.
const WRITER_EXCLUSION_MILLIS: u64 = 120_000;

/// Reclamation publishes WAL-first commits and changes roots outside a
/// managed mutation, and upkeep runs it beside commits: each slice's root
/// step holds the Home journal writer, so commits wait for that step instead
/// of racing or refusing, and take the writer between slices instead of
/// waiting for the whole reclamation. Work that changes no root runs first,
/// without the writer ([`prepare_slice`]); only the root step holds it
/// ([`run_held`]). A writer that stays busy, or a request that stops, defers
/// what is left to the next checkpoint.
pub(crate) fn after_checkpoint(
    serving: &ServingPhysicalRuntime,
    execution: &ExecutionRequest<'_, '_>,
) -> Result<(), Failure> {
    if execution.consult().is_err() {
        return Ok(());
    }
    let Some(interruption) = retain_interruption_view(execution) else {
        return Ok(());
    };
    let mut writer = WriterWait::new();
    let mut schedule = ReclaimSchedule::new();
    let mut round_ceiling = None;
    while let Some(slice) = schedule.next_slice() {
        if execution.consult().is_err() {
            return Ok(());
        }
        let round = schedule.round();
        let outcome = match prepare_slice(serving, execution, round, slice, &mut round_ceiling) {
            Prepared::Answered(outcome) => outcome,
            Prepared::Held(work) => {
                let run = || run_held(serving, execution, work);
                let Some(outcome) = writer.excluding(serving, &interruption, run) else {
                    return Ok(());
                };
                outcome
            }
        };
        schedule.record(outcome?)?;
        if schedule.next_slice().is_some() && serving.has_waiting_home_journal_writer() {
            yield_writer();
        }
    }
    Ok(())
}

pub(crate) fn retain_interruption_view(
    execution: &ExecutionRequest<'_, '_>,
) -> Option<ExecutionInterruptionView> {
    // Leased `in_scope` lends the effective lease; serial entry runs directly.
    let retain = |lease: Option<&worth_execution::ExecutionResourceLease<'_>>| {
        execution
            .run_native_with_checkpoint(|context| context.retain_interruption_view(lease))
            .ok()
            .and_then(|(view, _)| view.ok())
    };
    if execution.is_leased() {
        execution.in_scope(retain).ok().flatten()
    } else {
        retain(None)
    }
}

/// What a slice's unheld phase left: its answer, or the root step its writer
/// hold runs.
enum Prepared {
    Answered(Result<SliceOutcome, Failure>),
    Held(HeldStep),
}

/// The root step one writer hold runs: nothing in it selects, scans or
/// completes a checkpoint the unheld phase could have.
enum HeldStep {
    /// The repack of the generation the unheld selection named and covered.
    Repack(PhysicalSealedRepackCandidate),
    Evacuate {
        moves: u64,
    },
    Reclaim(PhysicalReclaimBudget),
}

/// Runs the part of `slice` that changes no root, without the writer.
///
/// A repack slice (one generation, `SLICE_GENERATIONS`) selects and covers
/// its generation here; a selection that names none answers the slice with
/// no hold. The trailing
/// repack checkpoint is a fuzzy Store checkpoint: like the Home checkpoint,
/// it orders WAL-first installs behind its own install fence and changes no
/// committed root, so it runs entirely here.
fn prepare_slice(
    serving: &ServingPhysicalRuntime,
    execution: &ExecutionRequest<'_, '_>,
    round: usize,
    slice: Slice,
    round_ceiling: &mut Option<(usize, Option<PhysicalSealedRepackCeiling>)>,
) -> Prepared {
    match slice {
        Slice::Repack { .. } => {
            let ceiling = match *round_ceiling {
                Some((captured, ceiling)) if captured == round => ceiling,
                _ => {
                    let ceiling = serving.sealed_repack_ceiling();
                    *round_ceiling = Some((round, ceiling));
                    ceiling
                }
            };
            match serving.select_sealed_repack_within_request(execution, ceiling) {
                Ok(PhysicalSealedRepackSelection::Selected(candidate)) => {
                    Prepared::Held(HeldStep::Repack(candidate))
                }
                Ok(PhysicalSealedRepackSelection::Ended(end)) => {
                    let pass = PhysicalSealedPageRepackPass {
                        repacked_generations: 0,
                        end,
                    };
                    Prepared::Answered(Ok(SliceOutcome::Repacked(pass)))
                }
                Err(WorkCeilingDenial::Stopped(_)) => Prepared::Answered(Ok(SliceOutcome::Stopped)),
                Err(denial) => Prepared::Answered(Err(Failure::Execution(denial))),
            }
        }
        Slice::RepackCheckpoint => Prepared::Answered(
            match serving.complete_sealed_repack_checkpoint_within_request(execution) {
                Ok(false) if execution.consult().is_err() => Ok(SliceOutcome::Stopped),
                Ok(_) => Ok(SliceOutcome::RepackCheckpointed),
                Err(WorkCeilingDenial::Stopped(_)) => Ok(SliceOutcome::Stopped),
                Err(denial) => Err(Failure::Execution(denial)),
            },
        ),
        Slice::Evacuate { moves } => Prepared::Held(HeldStep::Evacuate { moves }),
        Slice::Reclaim(budget) => Prepared::Held(HeldStep::Reclaim(budget)),
    }
}

/// Runs one slice's root step under the writer, funded through `execution`.
fn run_held(
    serving: &ServingPhysicalRuntime,
    execution: &ExecutionRequest<'_, '_>,
    step: HeldStep,
) -> Result<SliceOutcome, Failure> {
    let placement = crate::open::physical_admission::placement();
    match step {
        HeldStep::Repack(candidate) => continued(
            serving.repack_selected_within_request(execution, placement, candidate),
            SliceOutcome::Repacked,
        ),
        HeldStep::Evacuate { moves } => continued(
            serving.evacuate_arenas_within_request(execution, placement, moves),
            SliceOutcome::Evacuated,
        ),
        HeldStep::Reclaim(budget) => continued(
            serving.reclaim_with_named_blobs(execution, budget, placement),
            SliceOutcome::Reclaimed,
        ),
    }
}

fn continued<Pass>(
    pass: Result<Pass, (Pass, WorkCeilingDenial)>,
    outcome: fn(Pass) -> SliceOutcome,
) -> Result<SliceOutcome, Failure> {
    match pass {
        Ok(pass) => Ok(outcome(pass)),
        Err((_, WorkCeilingDenial::Stopped(_))) => Ok(SliceOutcome::Stopped),
        Err((_, denial)) => Err(Failure::Execution(denial)),
    }
}

/// Lets a commit waiting at writer admission take the writer before the next
/// slice: releasing it wakes the waiters, but this thread would otherwise
/// readmit itself before any of them runs.
fn yield_writer() {
    std::thread::sleep(Duration::from_millis(1));
}

/// The writer wait reclamation has left, spent by every slice's admission.
struct WriterWait {
    clock: MonotonicClock,
    remaining: Duration,
}

impl WriterWait {
    fn new() -> Self {
        Self {
            clock: MonotonicClock::system(),
            remaining: Duration::from_millis(WRITER_EXCLUSION_MILLIS),
        }
    }

    /// Runs `work` holding the Home journal writer; `None` when the writer
    /// stayed busy for the remaining wait or `interruption` stopped it.
    fn excluding<R>(
        &mut self,
        serving: &ServingPhysicalRuntime,
        interruption: &ExecutionInterruptionView,
        work: impl FnOnce() -> R,
    ) -> Option<R> {
        let millis = u64::try_from(self.remaining.as_millis()).unwrap_or(u64::MAX);
        let deadline = PhysicalMutationDeadline::after_milliseconds(millis)?;
        let asked = self.clock.now();
        serving.excluding_home_journal_writers(deadline, Some(interruption), || {
            let waited = self.clock.now().saturating_duration_since(asked);
            self.remaining = self.remaining.saturating_sub(waited);
            work()
        })
    }
}
