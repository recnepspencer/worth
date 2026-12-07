//! Keep a staged publication's redo bounded between physical writes.

use std::sync::Arc;
use std::time::Duration;

use worth_execution::ExecutionInterruptionView;
use worth_proof::TransitionOutcome;

use super::{AnchoredRecordOperationFailure as Failure, PublicationPlan};
use crate::physical_runtime::{
    PhysicalCheckpointOutcome, PhysicalCheckpointPoll, PhysicalCheckpointStartDeferred,
    PhysicalWalReclamationObservation, ServingPhysicalRuntime,
};

pub(super) fn reclaim_before_write(
    runtime: &ServingPhysicalRuntime,
    plan: &PublicationPlan,
    interruption: Option<&Arc<ExecutionInterruptionView>>,
) -> Result<(), Failure> {
    if !runtime.physical_retention_checkpoint_due() {
        return Ok(());
    }
    let clock = runtime.monotonic_clock();
    let until = clock
        .now()
        .checked_add(Duration::from_millis(plan.deadline.signal_deadline().get()))
        .ok_or(Failure::RetentionCheckpointUnavailable(None))?;
    let checkpoints = runtime.checkpoints();
    // A physical checkpoint may cover the protected staging ledger without
    // changing the Home anchor. Do this before preparing the next mutation:
    // its candidate data and redo compete for the same growth allowance.
    while runtime.physical_retention_checkpoint_due() {
        check_live(interruption)?;
        let remaining = until.saturating_duration_since(clock.now());
        let deadline = u64::try_from(remaining.as_millis())
            .ok()
            .and_then(crate::physical_runtime::PhysicalMutationDeadline::after_milliseconds)
            .ok_or(Failure::RetentionCheckpointUnavailable(None))?;
        let request =
            super::super::release_basis::request(plan.name, plan.header.generation, deadline);
        match checkpoints
            .start_observing(request, interruption.cloned())
            .into_raw()
        {
            TransitionOutcome::Success(handle) => {
                let outcome = handle.wait();
                check_live(interruption)?;
                return match &outcome {
                    PhysicalCheckpointOutcome::Completed(checkpoint)
                        if matches!(
                            checkpoint.wal_reclamation(),
                            PhysicalWalReclamationObservation::Reclaimed(report)
                                if report.reclaimed_segments() > 0
                        ) || !runtime.physical_retention_checkpoint_due() =>
                    {
                        Ok(())
                    }
                    _ => Err(Failure::RetentionCheckpointUnavailable(Some(Box::new(
                        outcome,
                    )))),
                };
            }
            TransitionOutcome::Deferred(PhysicalCheckpointStartDeferred::CaptureAlreadyActive) => {
                if let Some(active) = checkpoints.active_capture() {
                    while matches!(active.poll(), PhysicalCheckpointPoll::Pending(_)) {
                        check_live(interruption)?;
                        let remaining = until.saturating_duration_since(clock.now());
                        if remaining.is_zero() {
                            return Err(Failure::RetentionCheckpointUnavailable(None));
                        }
                        std::thread::sleep(remaining.min(Duration::from_millis(1)));
                    }
                }
            }
            _ => return Err(Failure::RetentionCheckpointUnavailable(None)),
        }
    }
    Ok(())
}

fn check_live(interruption: Option<&Arc<ExecutionInterruptionView>>) -> Result<(), Failure> {
    if let Some(view) = interruption {
        view.check_live().map_err(Failure::OriginalRequestStopped)?;
    }
    Ok(())
}
