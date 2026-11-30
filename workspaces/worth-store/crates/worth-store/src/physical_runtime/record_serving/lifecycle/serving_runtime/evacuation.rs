//! Bounded arena evacuation, scheduled by Home maintenance.
//!
//! Released and rewritten extents leave holes an arena file never gives back:
//! its length is its allocation high-water mark. A sparse arena is drained by
//! copying each live extent into another arena through the WAL-owned extent
//! copy (`PhysicalExtentCopyRecord`), whose source range then retires as an
//! ordinary displaced extent; an arena with nothing left is admitted as a
//! displaced arena, and the reclaim pass deletes its file once no live root,
//! pin, lease or reader reaches a root at or below its source. Every step here
//! is one producer poll or one copy advance, funded by the caller's request,
//! and stops early on cancellation or the move budget. Foreground commits never
//! run it.

use std::sync::atomic::{AtomicU64, Ordering};

use super::ServingPhysicalRuntime;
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
    /// No arena is sparse enough to drain.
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
    /// Drains sparse arenas by at most `max_moves` extent copies, each step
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
        let stepped = request
            .run_native_with_checkpoint(|context| {
                let mut admit = || {
                    if context.has_accounting() {
                        context.checkpoint(1)
                    } else {
                        context.poll()
                    }
                    .map_err(WorkCeilingDenial::Stopped)
                };
                self.evacuate_checked(placement, max_moves, &mut pass, &mut admit)
            })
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
    ) -> Result<(), Stop> {
        let submission = self.record_submission();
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
            if !self.move_extent(&submission, progress.phase, admit)? {
                pass.end = PhysicalArenaEvacuationPassEnd::Refused;
                return Ok(());
            }
            pass.moved_extents += 1;
        }
    }

    /// Copies, adopts and finalizes one extent. `false` when the copy was
    /// refused; an abandoned copy is cancelled through its WAL owner.
    fn move_extent<Stop>(
        &self,
        submission: &PhysicalRecordSubmission,
        mut phase: PhysicalExtentCopyPhase,
        admit: &mut impl FnMut() -> Result<(), Stop>,
    ) -> Result<bool, Stop> {
        for _ in 0..COPY_ADVANCES {
            if phase == PhysicalExtentCopyPhase::ReadyForAdoption {
                break;
            }
            if let Err(stop) = admit() {
                let _ = submission.cancel_extent_copy();
                return Err(stop);
            }
            match submission.advance_extent_copy() {
                Ok(next) => phase = next.phase,
                Err(RecordAppendError::Denied(RecordAppendDenial::PhysicalPressure)) => {
                    std::thread::yield_now();
                }
                Err(_) => {
                    let _ = submission.cancel_extent_copy();
                    return Ok(false);
                }
            }
        }
        if phase != PhysicalExtentCopyPhase::ReadyForAdoption {
            let _ = submission.cancel_extent_copy();
            return Ok(false);
        }
        let Ok(prepared) = submission.prepare_completed_extent_copy() else {
            let _ = submission.cancel_extent_copy();
            return Ok(false);
        };
        if !matches!(prepared.execute(), PhysicalMutationOutcome::Completed(_)) {
            return Ok(false);
        }
        for _ in 0..FINALIZE_CHECKPOINTS {
            admit()?;
            let Some(checkpoint) = self.evacuation_checkpoint() else {
                return Ok(false);
            };
            match submission.finalize_extent_copy(&checkpoint) {
                Ok(PhysicalExtentCopyResolutionProgress::Resolved) => return Ok(true),
                Ok(PhysicalExtentCopyResolutionProgress::AwaitingCheckpoint { .. }) => {}
                Err(_) => return Ok(false),
            }
        }
        Ok(false)
    }

    /// A completed fuzzy Store checkpoint, or `None` when it did not complete.
    pub(super) fn evacuation_checkpoint(
        &self,
    ) -> Option<crate::physical_runtime::CompletedPhysicalCheckpoint> {
        let request = PhysicalCheckpointRequest::fuzzy(
            PhysicalCheckpointIdempotencyKey::new(fresh_material(b"arenaevk")),
            PhysicalCheckpointDeadline::after_milliseconds(30_000)
                .expect("evacuation checkpoint deadline is nonzero"),
        );
        let TransitionOutcome::Success(handle) = self.checkpoints().start(request).into_raw()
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
