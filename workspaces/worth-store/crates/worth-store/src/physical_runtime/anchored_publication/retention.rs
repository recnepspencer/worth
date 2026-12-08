//! Reclaim redo before writing another provisional record or member batch.
use std::sync::Arc;
use std::time::{Duration, Instant};

use worth_execution::{ExecutionInterruptionView, MapKernelStop, MonotonicClock};
use worth_proof::TransitionOutcome;

use super::super::{
    PhysicalCheckpointHandle, PhysicalCheckpointOutcome, PhysicalCheckpointPoll,
    PhysicalCheckpointRequest, PhysicalCheckpointStartDeferred, PhysicalMutationDeadline,
    PhysicalWalReclamationObservation, ServingPhysicalRuntime,
};
use super::check_request;

#[derive(Clone, Copy)]
pub(in crate::physical_runtime) enum CaptureWait {
    /// A journal chunk writer bounds its wait even after its own capture starts.
    JournalChunk,
    /// A staged writer owns the result of its capture within the remaining budget.
    StagedMember,
}

impl CaptureWait {
    fn binding_checkpoint_due(self, runtime: &ServingPhysicalRuntime) -> bool {
        matches!(self, Self::StagedMember) && runtime.idempotency_binding_checkpoint_due()
    }
}

pub(in crate::physical_runtime) enum ReclamationFailure {
    Interrupted(MapKernelStop),
    Unavailable(Option<Box<PhysicalCheckpointOutcome>>),
}

pub(in crate::physical_runtime) fn reclaim_before_write(
    runtime: &ServingPhysicalRuntime,
    deadline: PhysicalMutationDeadline,
    interruption: Option<&Arc<ExecutionInterruptionView>>,
    policy: CaptureWait,
    mut request: impl FnMut(PhysicalMutationDeadline) -> PhysicalCheckpointRequest,
) -> Result<(), ReclamationFailure> {
    let mut wal_due = runtime.physical_retention_checkpoint_due();
    let mut binding_due = policy.binding_checkpoint_due(runtime);
    if !wal_due && !binding_due {
        return Ok(());
    }
    let clock = runtime.monotonic_clock();
    let until = clock
        .now()
        .checked_add(Duration::from_millis(deadline.signal_deadline().get()))
        .ok_or(ReclamationFailure::Unavailable(None))?;
    let wait = Wait {
        clock,
        until,
        interruption,
    };
    let checkpoints = runtime.checkpoints();
    while wal_due || binding_due {
        let remaining = wait.remaining()?;
        let capture_deadline = match policy {
            CaptureWait::JournalChunk => deadline,
            CaptureWait::StagedMember => u64::try_from(remaining.as_millis())
                .ok()
                .and_then(PhysicalMutationDeadline::after_milliseconds)
                .ok_or(ReclamationFailure::Unavailable(None))?,
        };
        match checkpoints
            .start_observing(request(capture_deadline), interruption.cloned())
            .into_raw()
        {
            TransitionOutcome::Success(handle) => {
                let outcome = match policy {
                    CaptureWait::JournalChunk => wait.settle(handle)?,
                    CaptureWait::StagedMember => {
                        let outcome = handle.wait();
                        wait.check_request()?;
                        outcome
                    }
                };
                let completed = matches!(outcome, PhysicalCheckpointOutcome::Completed(_));
                if !completed || wal_due && !completed_reclamation(runtime, &outcome) {
                    if matches!(policy, CaptureWait::JournalChunk) && !completed {
                        wait.remaining()?;
                    }
                    return Err(ReclamationFailure::Unavailable(Some(Box::new(outcome))));
                }
                if !policy.binding_checkpoint_due(runtime) {
                    return Ok(());
                }
            }
            TransitionOutcome::Deferred(PhysicalCheckpointStartDeferred::CaptureAlreadyActive) => {
                if let Some(active) = checkpoints.active_capture() {
                    wait.settle(active)?;
                }
                if matches!(policy, CaptureWait::JournalChunk) {
                    wait.backoff()?;
                    wait.remaining()?;
                }
            }
            _ => {
                if matches!(policy, CaptureWait::JournalChunk) {
                    wait.remaining()?;
                }
                return Err(ReclamationFailure::Unavailable(None));
            }
        }
        wal_due = runtime.physical_retention_checkpoint_due();
        binding_due = policy.binding_checkpoint_due(runtime);
    }
    Ok(())
}

fn completed_reclamation(
    runtime: &ServingPhysicalRuntime,
    outcome: &PhysicalCheckpointOutcome,
) -> bool {
    matches!(outcome, PhysicalCheckpointOutcome::Completed(checkpoint)
        if matches!(checkpoint.wal_reclamation(), PhysicalWalReclamationObservation::Reclaimed(report)
            if report.reclaimed_segments() > 0)
        || !runtime.physical_retention_checkpoint_due())
}

struct Wait<'a> {
    clock: &'a MonotonicClock,
    until: Instant,
    interruption: Option<&'a Arc<ExecutionInterruptionView>>,
}

impl Wait<'_> {
    fn check_request(&self) -> Result<(), ReclamationFailure> {
        check_request(self.interruption.map(Arc::as_ref)).map_err(ReclamationFailure::Interrupted)
    }

    fn remaining(&self) -> Result<Duration, ReclamationFailure> {
        self.check_request()?;
        self.until
            .checked_duration_since(self.clock.now())
            .filter(|remaining| !remaining.is_zero())
            .ok_or(ReclamationFailure::Unavailable(None))
    }

    fn backoff(&self) -> Result<(), ReclamationFailure> {
        std::thread::sleep(self.remaining()?.min(Duration::from_millis(1)));
        Ok(())
    }

    fn settle(
        &self,
        handle: PhysicalCheckpointHandle,
    ) -> Result<PhysicalCheckpointOutcome, ReclamationFailure> {
        loop {
            match handle.poll() {
                PhysicalCheckpointPoll::Terminal(outcome) => return Ok(outcome),
                PhysicalCheckpointPoll::Pending(_) => self.backoff()?,
            }
        }
    }
}
