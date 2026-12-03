//! Bounded arena evacuation, scheduled by Home maintenance.
//!
//! Released and rewritten extents leave holes an arena file never gives back:
//! its length is its allocation high-water mark. A selected arena is drained by
//! copying each live extent into another arena through the WAL-owned extent
//! copy (`PhysicalExtentCopyRecord`), whose source range then retires as an
//! ordinary displaced extent; an arena with nothing left is admitted as a
//! displaced arena, and the reclaim pass deletes its file once no live root,
//! pin, lease or reader reaches a root at or below its source. Every step here
//! is one producer poll or one copy advance, funded by the caller's request,
//! and stops early on cancellation or the move budget. Foreground commits never
//! run it.
//!
//! One copy owns the copy obligation at a time, from its durable intent until
//! a covering checkpoint resolves it, so every pass first deals with what an
//! earlier one left (`ExtentCopyResidue`). A copy the caller's cancellation
//! or deadline stopped stays live and the next pass resumes it. A copy that
//! was refused or recovered after a crash is settled: an unpublished one is
//! cancelled through its WAL owner, a published one finalized, each resolved
//! by the checkpoints that cover it, which observe the caller's interruption.
//! One staged in an arena no root has published is held instead, since
//! cancelling it would orphan that arena's file.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use super::ServingPhysicalRuntime;
use crate::physical_runtime::record_serving::publication::ExtentCopyResidue;
use crate::physical_runtime::{
    AdmittedRecordPlacementPolicy, PhysicalArenaEvacuationPreparationOutcome as Outcome,
    PhysicalCheckpointDeadline, PhysicalCheckpointIdempotencyKey, PhysicalCheckpointOutcome,
    PhysicalCheckpointRequest, PhysicalExtentCopyPhase, PhysicalExtentCopyResolutionProgress,
    PhysicalMutationDeadline, PhysicalMutationIdempotencyKey, PhysicalMutationIdempotencyMaterial,
    PhysicalMutationOutcome, PhysicalMutationRequest, PhysicalRecordSubmission, RecordAppendDenial,
    RecordAppendError,
};
use worth_proof::TransitionOutcome;

/// Producer polls one pass may spend scanning routes for a source extent.
const SCAN_POLLS: usize = 1024;
/// Copy advances one extent move may take before it is abandoned.
const COPY_ADVANCES: usize = 1 << 16;
/// Checkpoints a copy's finalization may take (it needs two).
const FINALIZE_CHECKPOINTS: usize = 4;

/// How one evacuation pass ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhysicalArenaEvacuationPassEnd {
    /// No arena qualifies for evacuation.
    Idle,
    /// The move budget was spent; a later pass continues.
    BudgetExhausted,
    /// A drained arena is admitted for retirement, or waits on a release,
    /// a protected root or allocator headroom; the reclaim pass continues it.
    AwaitingRetirement,
    /// The producer or a copy refused; the next pass starts over.
    Refused,
}

/// Extents one evacuation pass moved and how it ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PhysicalArenaEvacuationPass {
    pub moved_extents: u64,
    pub end: PhysicalArenaEvacuationPassEnd,
}

impl ServingPhysicalRuntime {
    /// Drains selected arenas by at most `max_moves` extent copies, each step
    /// funded through `request`. An interruption reports progress made so far.
    pub fn evacuate_arenas_within_request(
        &self,
        request: &worth_execution::ExecutionRequest<'_, '_>,
        placement: AdmittedRecordPlacementPolicy,
        max_moves: u64,
    ) -> Result<
        PhysicalArenaEvacuationPass,
        (
            PhysicalArenaEvacuationPass,
            worth_execution::WorkCeilingDenial,
        ),
    > {
        use worth_execution::WorkCeilingDenial;
        let mut pass = PhysicalArenaEvacuationPass {
            moved_extents: 0,
            end: PhysicalArenaEvacuationPassEnd::Idle,
        };
        let stepped = super::request_lease::with_request_lease(request, |lease| {
            request.run_native_with_checkpoint(|context| {
                let interruption = context
                    .retain_interruption_view(lease)
                    .ok()
                    .map(std::sync::Arc::new);
                let mut admit = || {
                    if context.has_accounting() {
                        context.checkpoint(1)
                    } else {
                        context.poll()
                    }
                    .map_err(WorkCeilingDenial::Stopped)
                };
                self.evacuate_checked(
                    placement,
                    max_moves,
                    &mut pass,
                    &mut admit,
                    interruption.as_ref(),
                )
            })
        })
        .and_then(|stepped| stepped)
        .map_err(|stop| (pass, stop))?;
        stepped.0.map_err(|stop| (pass, stop))?;
        Ok(pass)
    }

    fn evacuate_checked<Stop>(
        &self,
        placement: AdmittedRecordPlacementPolicy,
        max_moves: u64,
        pass: &mut PhysicalArenaEvacuationPass,
        admit: &mut impl FnMut() -> Result<(), Stop>,
        interruption: Option<&Arc<worth_execution::ExecutionInterruptionView>>,
    ) -> Result<(), Stop> {
        if max_moves == 0 {
            pass.end = PhysicalArenaEvacuationPassEnd::BudgetExhausted;
            return Ok(());
        }
        let submission = self.record_submission();
        match self.settle_copy_residue(&submission, admit, interruption)? {
            Residue::Clear => {}
            Residue::Moved => pass.moved_extents += 1,
            Residue::Deferred => {
                pass.end = PhysicalArenaEvacuationPassEnd::BudgetExhausted;
                return Ok(());
            }
            Residue::Blocked => {
                pass.end = PhysicalArenaEvacuationPassEnd::Refused;
                return Ok(());
            }
        }
        loop {
            if pass.moved_extents >= max_moves {
                pass.end = PhysicalArenaEvacuationPassEnd::BudgetExhausted;
                return Ok(());
            }
            let Some(key) = mutation_key(&submission) else {
                pass.end = PhysicalArenaEvacuationPassEnd::Refused;
                return Ok(());
            };
            let mut polled = None;
            for _ in 0..SCAN_POLLS {
                admit()?;
                let Some(request) = mutation_request(&key) else {
                    break;
                };
                match submission.prepare_arena_evacuation(placement, request) {
                    Ok(Outcome::ScanPending) => continue,
                    other => {
                        polled = Some(other);
                        break;
                    }
                }
            }
            let progress = match polled {
                Some(Ok(Outcome::Copying(progress))) => progress,
                Some(Ok(Outcome::Idle)) => {
                    pass.end = PhysicalArenaEvacuationPassEnd::Idle;
                    return Ok(());
                }
                Some(Ok(
                    Outcome::EmptyAwaitingRetirement { .. } | Outcome::RetirementWaiting { .. },
                )) => {
                    pass.end = PhysicalArenaEvacuationPassEnd::AwaitingRetirement;
                    return Ok(());
                }
                // The scan quantum ran out: a later pass resumes it.
                None => {
                    pass.end = PhysicalArenaEvacuationPassEnd::BudgetExhausted;
                    return Ok(());
                }
                Some(Ok(Outcome::ScanPending | Outcome::Rewrite(_)) | Err(_)) => {
                    pass.end = PhysicalArenaEvacuationPassEnd::Refused;
                    return Ok(());
                }
            };
            match self.move_extent(&submission, progress.phase, admit, interruption)? {
                MoveOutcome::Moved => pass.moved_extents += 1,
                MoveOutcome::Deferred => {
                    pass.end = PhysicalArenaEvacuationPassEnd::BudgetExhausted;
                    return Ok(());
                }
                MoveOutcome::Refused => {
                    // Settle what the refused move left now, when budget allows,
                    // so the next pass starts clean either way.
                    self.settle_copy_residue(&submission, admit, interruption)?;
                    pass.end = PhysicalArenaEvacuationPassEnd::Refused;
                    return Ok(());
                }
            }
        }
    }

    /// Copies, adopts and finalizes one extent. On refusal, abandons the copy
    /// safely (cancelling only when pre-intent or staged in a published arena,
    /// and otherwise parking it as `Held` without writing `Kind::Cancelled`).
    /// Exhausting `COPY_ADVANCES` or hitting a caller stop leaves the copy live
    /// for the next pass to resume.
    fn move_extent<Stop>(
        &self,
        submission: &PhysicalRecordSubmission,
        mut phase: PhysicalExtentCopyPhase,
        admit: &mut impl FnMut() -> Result<(), Stop>,
        interruption: Option<&Arc<worth_execution::ExecutionInterruptionView>>,
    ) -> Result<MoveOutcome, Stop> {
        for _ in 0..COPY_ADVANCES {
            if phase == PhysicalExtentCopyPhase::ReadyForAdoption {
                break;
            }
            // A stopped caller leaves the copy live; the next pass resumes it.
            admit()?;
            match submission.advance_extent_copy() {
                Ok(next) => phase = next.phase,
                Err(RecordAppendError::Denied(RecordAppendDenial::PhysicalPressure)) => {
                    std::thread::yield_now();
                }
                Err(_) => {
                    submission.abandon_evacuation_copy();
                    return Ok(MoveOutcome::Refused);
                }
            }
        }
        if phase != PhysicalExtentCopyPhase::ReadyForAdoption {
            return Ok(MoveOutcome::Deferred);
        }
        let Ok(prepared) = submission.prepare_completed_extent_copy() else {
            submission.abandon_evacuation_copy();
            return Ok(MoveOutcome::Refused);
        };
        // A publication that did not complete (proven no effect, refused,
        // indeterminate) leaves the copy to be settled or held safely.
        if !matches!(prepared.execute(), PhysicalMutationOutcome::Completed(_)) {
            return Ok(MoveOutcome::Refused);
        }
        Ok(
            if self.settle_copy_residue(submission, admit, interruption)? == Residue::Clear {
                MoveOutcome::Moved
            } else {
                MoveOutcome::Refused
            },
        )
    }

    /// Deals with the copy obligation an earlier copy holds: resumes a live
    /// evacuation copy, or cancels an unpublished copy on a published arena
    /// (a published copy refuses cancellation) and finalizes it across
    /// covering checkpoints.
    fn settle_copy_residue<Stop>(
        &self,
        submission: &PhysicalRecordSubmission,
        admit: &mut impl FnMut() -> Result<(), Stop>,
        interruption: Option<&Arc<worth_execution::ExecutionInterruptionView>>,
    ) -> Result<Residue, Stop> {
        match submission.extent_copy_residue() {
            ExtentCopyResidue::None => return Ok(Residue::Clear),
            ExtentCopyResidue::Busy | ExtentCopyResidue::Held => return Ok(Residue::Blocked),
            ExtentCopyResidue::Resume(phase) => {
                return match self.move_extent(submission, phase, admit, interruption)? {
                    MoveOutcome::Moved => Ok(Residue::Moved),
                    MoveOutcome::Deferred => Ok(Residue::Deferred),
                    MoveOutcome::Refused => {
                        if submission.extent_copy_residue() == ExtentCopyResidue::Settle {
                            let _ =
                                self.finish_settle_obligation(submission, admit, interruption)?;
                        }
                        Ok(Residue::Blocked)
                    }
                };
            }
            ExtentCopyResidue::Settle => {}
        }
        Ok(
            if self.finish_settle_obligation(submission, admit, interruption)? {
                Residue::Clear
            } else {
                Residue::Blocked
            },
        )
    }

    fn finish_settle_obligation<Stop>(
        &self,
        submission: &PhysicalRecordSubmission,
        admit: &mut impl FnMut() -> Result<(), Stop>,
        interruption: Option<&Arc<worth_execution::ExecutionInterruptionView>>,
    ) -> Result<bool, Stop> {
        match submission.cancel_extent_copy() {
            Ok(PhysicalExtentCopyResolutionProgress::Resolved) => return Ok(true),
            Ok(PhysicalExtentCopyResolutionProgress::AwaitingCheckpoint { .. })
            | Err(RecordAppendError::Denied(RecordAppendDenial::PhysicalPressure)) => {}
            Err(_) => return Ok(false),
        }
        for _ in 0..FINALIZE_CHECKPOINTS {
            admit()?;
            let Some(checkpoint) = self.evacuation_checkpoint(interruption) else {
                return Ok(false);
            };
            match submission.finalize_extent_copy(&checkpoint) {
                Ok(PhysicalExtentCopyResolutionProgress::Resolved) => return Ok(true),
                Ok(PhysicalExtentCopyResolutionProgress::AwaitingCheckpoint { .. })
                | Err(RecordAppendError::Denied(RecordAppendDenial::PhysicalPressure)) => {}
                Err(_) => return Ok(false),
            }
        }
        Ok(false)
    }

    /// A completed fuzzy Store checkpoint, or `None` when it did not
    /// complete. It observes `interruption`, so the caller's cancellation or
    /// deadline ends it instead of a wait past them.
    pub(super) fn evacuation_checkpoint(
        &self,
        interruption: Option<&Arc<worth_execution::ExecutionInterruptionView>>,
    ) -> Option<crate::physical_runtime::CompletedPhysicalCheckpoint> {
        if interruption.is_some_and(|view| view.check_live().is_err()) {
            return None;
        }
        let request = PhysicalCheckpointRequest::fuzzy(
            PhysicalCheckpointIdempotencyKey::new(fresh_material(b"arenaevk")),
            PhysicalCheckpointDeadline::after_milliseconds(30_000)
                .expect("evacuation checkpoint deadline is nonzero"),
        );
        let TransitionOutcome::Success(handle) = self
            .checkpoints()
            .start_observing(request, interruption.cloned())
            .into_raw()
        else {
            return None;
        };
        match handle.wait() {
            PhysicalCheckpointOutcome::Completed(completed) => Some(completed),
            PhysicalCheckpointOutcome::ProvenNoEffect(_)
            | PhysicalCheckpointOutcome::Indeterminate(_) => None,
        }
    }
}

/// Outcome of driving one evacuation copy to adoption and finalization.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MoveOutcome {
    Moved,
    /// Healthy copy ran out of advance steps; left live for the next pass.
    Deferred,
    Refused,
}

/// What dealing with an earlier copy's obligation left the pass with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Residue {
    /// No obligation remains.
    Clear,
    /// A resumed copy moved its extent and resolved.
    Moved,
    /// A resumed copy ran out of advance steps; left live for the next pass.
    Deferred,
    /// The obligation stays (held, owned elsewhere, or not yet resolved).
    Blocked,
}

/// One key per extent move: every producer poll for that move retries it.
pub(super) fn mutation_key(
    submission: &PhysicalRecordSubmission,
) -> Option<PhysicalMutationIdempotencyKey> {
    submission
        .issue_idempotency_key(PhysicalMutationIdempotencyMaterial::new(fresh_material(
            b"arenaevm",
        )))
        .ok()
}

pub(super) fn mutation_request(
    key: &PhysicalMutationIdempotencyKey,
) -> Option<PhysicalMutationRequest> {
    Some(PhysicalMutationRequest::platform_durable(
        key.clone(),
        PhysicalMutationDeadline::after_milliseconds(120_000)?,
    ))
}

/// Domain-separated material no earlier attempt in this process reused.
fn fresh_material(domain: &[u8; 8]) -> [u8; 32] {
    static ATTEMPT: AtomicU64 = AtomicU64::new(1);
    let mut material = [0u8; 32];
    material[..8].copy_from_slice(domain);
    material[8..16].copy_from_slice(&ATTEMPT.fetch_add(1, Ordering::Relaxed).to_le_bytes());
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos());
    material[16..32].copy_from_slice(&nanos.to_le_bytes());
    material
}
