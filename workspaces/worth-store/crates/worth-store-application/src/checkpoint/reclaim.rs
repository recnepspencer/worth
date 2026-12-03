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
//! checkpoint.
use super::ApplicationHomeReclamationFailure as Failure;
use worth_execution::{ExecutionRequest, WorkCeilingDenial};
use worth_store::physical_runtime::{
    PhysicalArenaEvacuationPassEnd, PhysicalMutationDeadline, PhysicalReclaimBudget,
    PhysicalReclaimPassEnd, PhysicalRetirementDenial, PhysicalSealedPageRepackPassEnd,
    ServingPhysicalRuntime,
};

/// Artifacts and bytes one reclaim pass may retire.
const PASS_ARTIFACTS: u64 = 64;
const PASS_BYTES: u64 = 64 * 1024 * 1024;
/// Reclaim passes one round may run.
const PASSES: usize = 4;
/// Extents one round may copy out of a sparse arena.
const EVACUATION_MOVES: u64 = 64;
/// Sealed generations one round may repack.
const REPACK_GENERATIONS: u64 = 16;
/// Repack-evacuate-reclaim rounds one checkpoint may run.
const ROUNDS: usize = 2;
/// How long reclamation waits for in-flight commits to leave the writer.
const WRITER_EXCLUSION_MILLIS: u64 = 120_000;

/// Reclamation publishes WAL-first commits and changes roots outside a
/// managed mutation, and upkeep runs it beside commits: it holds the Home
/// journal writer, so commits wait for it instead of racing or refusing.
/// A writer that stays busy, or a request that stops while waiting for it,
/// defers it to the next checkpoint.
pub(crate) fn after_checkpoint(
    serving: &ServingPhysicalRuntime,
    execution: &ExecutionRequest<'_, '_>,
) -> Result<(), Failure> {
    if execution.consult().is_err() {
        return Ok(());
    }
    let Some(deadline) = PhysicalMutationDeadline::after_milliseconds(WRITER_EXCLUSION_MILLIS)
    else {
        return Ok(());
    };
    let Some(interruption) = retain_interruption_view(execution) else {
        return Ok(());
    };
    serving
        .excluding_home_journal_writers(deadline, Some(&interruption), || {
            rounds(serving, execution)
        })
        .unwrap_or(Ok(()))
}

pub(crate) fn retain_interruption_view(
    execution: &ExecutionRequest<'_, '_>,
) -> Option<worth_execution::ExecutionInterruptionView> {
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

fn rounds(
    serving: &ServingPhysicalRuntime,
    execution: &ExecutionRequest<'_, '_>,
) -> Result<(), Failure> {
    for _ in 0..ROUNDS {
        let Some(repack) = continued(serving.repack_sealed_pages_within_request(
            execution,
            crate::open::physical_admission::placement(),
            REPACK_GENERATIONS,
        ))?
        else {
            return Ok(());
        };
        let repacked = repack.repacked_generations > 0
            || repack.end == PhysicalSealedPageRepackPassEnd::BudgetExhausted;
        // A stopped request (cancelled or past its deadline) ends the round.
        let Some(evacuation) = continued(serving.evacuate_arenas_within_request(
            execution,
            crate::open::physical_admission::placement(),
            EVACUATION_MOVES,
        ))?
        else {
            return Ok(());
        };
        if !reclaim(serving, execution)? {
            return Ok(());
        }
        let evacuated = evacuation.moved_extents > 0
            || evacuation.end == PhysicalArenaEvacuationPassEnd::AwaitingRetirement;
        if !repacked && !evacuated {
            return Ok(());
        }
    }
    Ok(())
}

/// Runs bounded reclaim passes; `false` once the request stopped.
fn reclaim(
    serving: &ServingPhysicalRuntime,
    execution: &ExecutionRequest<'_, '_>,
) -> Result<bool, Failure> {
    use PhysicalRetirementDenial as Denial;
    for _ in 0..PASSES {
        let Some(pass) = continued(serving.reclaim_within_request(
            execution,
            PhysicalReclaimBudget::new(PASS_ARTIFACTS, PASS_BYTES),
        ))?
        else {
            return Ok(false);
        };
        match pass.end {
            PhysicalReclaimPassEnd::BudgetExhausted => {}
            PhysicalReclaimPassEnd::Drained
            | PhysicalReclaimPassEnd::Denied(
                Denial::Absent | Denial::Protected | Denial::Waiting | Denial::ArenaIndexCapacity,
            ) => break,
            PhysicalReclaimPassEnd::Denied(denial) => return Err(Failure::Retirement(denial)),
        }
    }
    Ok(true)
}

fn continued<Pass>(pass: Result<Pass, (Pass, WorkCeilingDenial)>) -> Result<Option<Pass>, Failure> {
    match pass {
        Ok(pass) => Ok(Some(pass)),
        Err((_, WorkCeilingDenial::Stopped(_))) => Ok(None),
        Err((_, denial)) => Err(Failure::Execution(denial)),
    }
}
