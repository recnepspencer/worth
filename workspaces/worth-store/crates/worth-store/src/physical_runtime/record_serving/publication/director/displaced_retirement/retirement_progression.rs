//! The publication owner carries a retirement claim through its covering
//! checkpoint and completion. Serving consumes only the resulting outcome.

use worth_proof::TransitionOutcome;

use super::{super::RecordPublicationDirector, DisplacedRetirementQueue};
use crate::physical_runtime::durability::{DisplacedArtifact, RetiredArtifact, RetirementClaim};
use crate::physical_runtime::{
    CompletedPhysicalCheckpoint, PhysicalCheckpointDeadline, PhysicalCheckpointIdempotencyKey,
    PhysicalCheckpointOutcome, PhysicalCheckpointRequest, PhysicalCheckpointSubmission,
    PhysicalRetirementDenial,
};

pub(in crate::physical_runtime) enum BoundedRetirementStep {
    Retired(DisplacedArtifact),
    SkippedCompleted,
    /// The extent stays charged: releasing it now would consume the arena
    /// range budget the allocator keeps for in-flight batch reservations.
    Deferred(RetiredArtifact),
    Drained,
    BudgetExhausted,
    Denied(PhysicalRetirementDenial),
}

/// What one bounded pass carries between its steps: artifacts deferred for
/// arena index headroom, and the latest covering checkpoint, reused while it
/// still covers the next claim so a pass pays one checkpoint, not one per
/// artifact.
#[derive(Default)]
pub(in crate::physical_runtime) struct RetirementPassState {
    deferred: Vec<RetiredArtifact>,
    covering: Option<CompletedPhysicalCheckpoint>,
}

impl RecordPublicationDirector {
    /// One bounded reclamation pass: steps until the budget, an execution
    /// interruption, a denial or nothing unprotected remains; deferred extents
    /// stay charged. The pass starts from the retained covering witness and
    /// leaves its own latest one for the next pass.
    pub(in crate::physical_runtime) fn reclaim_pass_checked<Stop>(
        &self,
        checkpoints: &PhysicalCheckpointSubmission,
        budget: crate::physical_runtime::PhysicalReclaimBudget,
        pass: &mut crate::physical_runtime::PhysicalReclaimPass,
        mut admit: impl FnMut() -> Result<(), Stop>,
    ) -> Result<(), Stop> {
        let mut state = RetirementPassState {
            deferred: Vec::new(),
            covering: self.checkpoints.covering(),
        };
        let stepped = self
            .retirement
            .reclaim_steps(pass, &mut admit, &mut state, |pass, state| {
                self.retire_displaced_artifact_step(
                    checkpoints,
                    |next| budget.admits(pass, next),
                    state,
                )
            });
        if let Some(covering) = &state.covering {
            self.checkpoints.retain_covering(covering);
        }
        stepped
    }

    pub(in crate::physical_runtime) fn retire_displaced_artifact(
        &self,
        checkpoints: &PhysicalCheckpointSubmission,
    ) -> Result<Option<DisplacedArtifact>, PhysicalRetirementDenial> {
        let mut pass = RetirementPassState::default();
        match self.retire_displaced_artifact_step(checkpoints, |_| true, &mut pass) {
            BoundedRetirementStep::Retired(displaced) => Ok(Some(displaced)),
            BoundedRetirementStep::SkippedCompleted => Ok(None),
            BoundedRetirementStep::Deferred(_) => Err(PhysicalRetirementDenial::ArenaIndexCapacity),
            BoundedRetirementStep::Drained => Err(PhysicalRetirementDenial::Absent),
            BoundedRetirementStep::Denied(denial) => Err(denial),
            BoundedRetirementStep::BudgetExhausted => {
                unreachable!("unbounded retirement accepts every artifact")
            }
        }
    }

    /// Runs one retirement step under `the displaced retirement queue`.
    ///
    /// For a fresh claim, canonical checkpoint coverage (`CanonicalCoverageBeforePrune`)
    /// is established *before* any durable intent or `PendingRetirementRelease`
    /// is installed, so checkpoint failure reverts cleanly without wedging
    /// pending releases. For an already-installed `PendingRetirementRelease`,
    /// the claim is never reverted on retryable checkpoint failures.
    pub(in crate::physical_runtime) fn retire_displaced_artifact_step(
        &self,
        checkpoints: &PhysicalCheckpointSubmission,
        admits: impl Fn(u64) -> bool,
        pass: &mut RetirementPassState,
    ) -> BoundedRetirementStep {
        let Some(_owner) = self.try_begin_retirement() else {
            return BoundedRetirementStep::Denied(PhysicalRetirementDenial::Waiting);
        };
        if self.has_pending_extent_release() {
            if self
                .retirement
                .pending_extent_release_bytes()
                .is_some_and(|bytes| !admits(bytes))
            {
                return BoundedRetirementStep::BudgetExhausted;
            }
            let displaced = match self.commit_extent_release_intent() {
                Ok(displaced) => displaced,
                Err(denial) => return BoundedRetirementStep::Denied(denial),
            };
            let checkpoint = match covering_checkpoint(checkpoints, displaced.artifact) {
                Ok(completed) => completed,
                Err(denial) => return BoundedRetirementStep::Denied(denial),
            };
            let captured = checkpoint.basis().source().root().generation();
            if !crate::physical_runtime::durability::checkpoint_covers(&displaced, captured) {
                return BoundedRetirementStep::Denied(PhysicalRetirementDenial::Retained);
            }
            #[cfg(feature = "certification-test-authority")]
            self.pause_retirement_kill(1);
            return match self.finish_retirement(displaced, Some(&checkpoint)) {
                Ok(()) => BoundedRetirementStep::Retired(displaced),
                Err(denial) => BoundedRetirementStep::Denied(denial),
            };
        }
        let displaced = match self
            .roots
            .root_owner
            .claim_retirement_within_budget(admits, &pass.deferred)
        {
            RetirementClaim::Claimed(displaced) => displaced,
            RetirementClaim::SkippedCompleted => return BoundedRetirementStep::SkippedCompleted,
            RetirementClaim::BudgetExhausted => return BoundedRetirementStep::BudgetExhausted,
            RetirementClaim::Absent => return BoundedRetirementStep::Drained,
            RetirementClaim::Denied(denial) => return BoundedRetirementStep::Denied(denial),
        };
        if !self.extent_release_keeps_allocation_headroom(displaced.artifact) {
            self.revert_retirement_claim(displaced.artifact);
            return BoundedRetirementStep::Deferred(displaced.artifact);
        }
        #[cfg(any(test, feature = "certification-test-authority"))]
        let skip_coverage = crate::physical_runtime::barrier_trace::m8_skip_checkpoint_coverage();
        #[cfg(not(any(test, feature = "certification-test-authority")))]
        let skip_coverage = false;
        let reusable = pass.covering.take().filter(|completed| {
            crate::physical_runtime::durability::checkpoint_covers(
                &displaced,
                completed.basis().source().root().generation(),
            )
        });
        let checkpoint = match reusable
            .map_or_else(|| covering_checkpoint(checkpoints, displaced.artifact), Ok)
        {
            Ok(completed) => Some(completed),
            Err(_) if skip_coverage => None,
            Err(denial) => {
                self.revert_retirement_claim(displaced.artifact);
                return BoundedRetirementStep::Denied(denial);
            }
        };
        if let Some(ref completed) = checkpoint {
            let captured = completed.basis().source().root().generation();
            if !skip_coverage
                && !crate::physical_runtime::durability::checkpoint_covers(&displaced, captured)
            {
                self.revert_retirement_claim(displaced.artifact);
                return BoundedRetirementStep::Denied(PhysicalRetirementDenial::Retained);
            }
        }
        if let Err(denial) = self.commit_fresh_retirement_intent(displaced) {
            return BoundedRetirementStep::Denied(denial);
        }
        #[cfg(feature = "certification-test-authority")]
        self.pause_retirement_kill(1);
        let outcome = match self.finish_retirement(displaced, checkpoint.as_ref()) {
            Ok(()) => BoundedRetirementStep::Retired(displaced),
            Err(denial) => BoundedRetirementStep::Denied(denial),
        };
        pass.covering = checkpoint;
        outcome
    }

    /// Whether retiring `artifact` leaves the arena allocator the batch share of its range
    /// budget for batch reservations, the headroom anchored member batches
    /// plan with. Segment and arena retirements free no arena range.
    fn extent_release_keeps_allocation_headroom(&self, artifact: RetiredArtifact) -> bool {
        let RetiredArtifact::Extent { range, .. } = artifact else {
            return true;
        };
        let preparation = self.roots.lock_preparation();
        preparation.arenas.as_ref().is_none_or(|owner| {
            owner
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .release_keeps_allocation_headroom(range)
        })
    }
}

impl DisplacedRetirementQueue {
    fn reclaim_steps<Stop>(
        &self,
        pass: &mut crate::physical_runtime::PhysicalReclaimPass,
        admit: &mut impl FnMut() -> Result<(), Stop>,
        state: &mut RetirementPassState,
        mut step: impl FnMut(
            &crate::physical_runtime::PhysicalReclaimPass,
            &mut RetirementPassState,
        ) -> BoundedRetirementStep,
    ) -> Result<(), Stop> {
        use crate::physical_runtime::PhysicalReclaimPassEnd as End;
        loop {
            admit()?;
            match step(pass, state) {
                BoundedRetirementStep::Retired(displaced) => {
                    pass.retired_artifacts += 1;
                    pass.retired_bytes = pass.retired_bytes.saturating_add(displaced.bytes);
                }
                BoundedRetirementStep::SkippedCompleted => {}
                BoundedRetirementStep::Deferred(artifact) => state.deferred.push(artifact),
                BoundedRetirementStep::Drained => return Ok(()),
                BoundedRetirementStep::BudgetExhausted => {
                    pass.end = End::BudgetExhausted;
                    return Ok(());
                }
                BoundedRetirementStep::Denied(denial) => {
                    pass.end = End::Denied(denial);
                    return Ok(());
                }
            }
        }
    }
}

fn covering_checkpoint(
    checkpoints: &PhysicalCheckpointSubmission,
    artifact: RetiredArtifact,
) -> Result<CompletedPhysicalCheckpoint, PhysicalRetirementDenial> {
    use std::sync::atomic::{AtomicU64, Ordering};
    // Two retirements sharing a generation—and retries after a transient
    // checkpoint failure—must not replay a prior failed checkpoint outcome.
    static ATTEMPT: AtomicU64 = AtomicU64::new(1);
    let attempt = ATTEMPT.fetch_add(1, Ordering::Relaxed);
    let mut key = [0u8; 32];
    key[..8].copy_from_slice(&artifact.generation().to_le_bytes());
    key[8..16].copy_from_slice(&artifact.id().to_le_bytes());
    key[16] = artifact.action_code(false);
    key[24..32].copy_from_slice(&attempt.to_le_bytes());
    let request = PhysicalCheckpointRequest::fuzzy(
        PhysicalCheckpointIdempotencyKey::new(key),
        PhysicalCheckpointDeadline::after_milliseconds(30_000)
            .expect("retirement checkpoint deadline is nonzero"),
    );
    let handle = match checkpoints.start(request).into_raw() {
        TransitionOutcome::Success(handle) => handle,
        TransitionOutcome::Failed(
            crate::physical_runtime::PhysicalCheckpointStartFailure::Capture(ref kind),
        ) if checkpoint_admission_waiting(kind) => return Err(PhysicalRetirementDenial::Waiting),
        _ => return Err(PhysicalRetirementDenial::Checkpoint),
    };
    match handle.wait() {
        PhysicalCheckpointOutcome::Completed(completed) => Ok(completed),
        PhysicalCheckpointOutcome::ProvenNoEffect(no_effect) => match no_effect.cause() {
            crate::physical_runtime::PhysicalCheckpointProvenNoEffectCause::DeniedBeforeCandidate(
                ref kind,
            )
            | crate::physical_runtime::PhysicalCheckpointProvenNoEffectCause::FailedAndCandidateRemoved(
                ref kind,
            ) if checkpoint_admission_waiting(kind) => Err(PhysicalRetirementDenial::Waiting),
            _ => Err(PhysicalRetirementDenial::Checkpoint),
        },
        PhysicalCheckpointOutcome::Indeterminate(_) => Err(PhysicalRetirementDenial::Checkpoint),
    }
}

fn checkpoint_admission_waiting(
    kind: &crate::physical_runtime::PhysicalCheckpointCaptureFailureKind,
) -> bool {
    matches!(
        kind,
        crate::physical_runtime::PhysicalCheckpointCaptureFailureKind::AdmissionUnavailable
    )
}
