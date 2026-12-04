//! Reclaim the redo of durable provisional records without advancing the journal.
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use worth_execution::{ExecutionInterruptionView, MonotonicClock};
use worth_proof::TransitionOutcome;

use crate::physical_runtime::{
    OrderedJournalBundleFailure as Failure, PhysicalCheckpointDeadline, PhysicalCheckpointHandle,
    PhysicalCheckpointIdempotencyKey, PhysicalCheckpointOutcome, PhysicalCheckpointPoll,
    PhysicalCheckpointRequest, PhysicalCheckpointStartDeferred, PhysicalMutationDeadline,
    PhysicalWalReclamationObservation, ServingPhysicalRuntime,
};

pub(super) fn reclaim_if_due(
    runtime: &ServingPhysicalRuntime,
    deadline: PhysicalMutationDeadline,
    interruption: Option<&Arc<ExecutionInterruptionView>>,
) -> Result<(), Failure> {
    if !runtime.physical_retention_checkpoint_due() {
        return Ok(());
    }
    let clock = runtime.monotonic_clock();
    let until = clock
        .now()
        .checked_add(Duration::from_millis(deadline.signal_deadline().get()))
        .ok_or(Failure::ChunkCheckpoint)?;
    let wait = CheckpointWait {
        clock,
        until,
        interruption,
    };
    reclaim(
        || runtime.physical_retention_checkpoint_due(),
        || wait.remaining().map(drop),
        || start_checkpoint(runtime, deadline, &wait),
        || wait.backoff(),
    )
}

struct CheckpointWait<'a> {
    clock: &'a MonotonicClock,
    until: Instant,
    interruption: Option<&'a Arc<ExecutionInterruptionView>>,
}

impl CheckpointWait<'_> {
    fn remaining(&self) -> Result<Duration, Failure> {
        if let Some(view) = self.interruption {
            view.check_live().map_err(Failure::OriginalRequestStopped)?;
        }
        self.until
            .checked_duration_since(self.clock.now())
            .filter(|remaining| !remaining.is_zero())
            .ok_or(Failure::ChunkCheckpoint)
    }

    fn backoff(&self) -> Result<(), Failure> {
        std::thread::sleep(self.remaining()?.min(Duration::from_millis(1)));
        Ok(())
    }

    fn settle(
        &self,
        handle: PhysicalCheckpointHandle,
    ) -> Result<PhysicalCheckpointOutcome, Failure> {
        loop {
            match handle.poll() {
                PhysicalCheckpointPoll::Terminal(outcome) => return Ok(outcome),
                PhysicalCheckpointPoll::Pending(_) => self.backoff()?,
            }
        }
    }
}

enum CheckpointProgress {
    Active,
    Completed { reclaimed: bool },
    ProvenNoEffect,
    Unavailable,
}

fn reclaim(
    due: impl Fn() -> bool,
    check_live: impl Fn() -> Result<(), Failure>,
    mut start: impl FnMut() -> Result<CheckpointProgress, Failure>,
    mut backoff: impl FnMut() -> Result<(), Failure>,
) -> Result<(), Failure> {
    while due() {
        check_live()?;
        match start()? {
            CheckpointProgress::Active => {
                backoff()?;
                check_live()?;
            }
            CheckpointProgress::Completed { reclaimed } => {
                return if reclaimed || !due() {
                    Ok(())
                } else {
                    Err(Failure::ChunkCheckpoint)
                };
            }
            CheckpointProgress::ProvenNoEffect | CheckpointProgress::Unavailable => {
                check_live()?;
                return Err(Failure::ChunkCheckpoint);
            }
        }
    }
    Ok(())
}

fn start_checkpoint(
    runtime: &ServingPhysicalRuntime,
    deadline: PhysicalMutationDeadline,
    wait: &CheckpointWait<'_>,
) -> Result<CheckpointProgress, Failure> {
    // A new attempt has its own completion, including after an earlier
    // publication left only a durable provisional prefix.
    static CHECKPOINT_ATTEMPT: AtomicU64 = AtomicU64::new(1);
    let mut key = [0_u8; 32];
    key[..8].copy_from_slice(b"ojchunk1");
    key[8..16].copy_from_slice(&runtime.runtime_identity().get().to_le_bytes());
    key[16..24].copy_from_slice(
        &CHECKPOINT_ATTEMPT
            .fetch_add(1, Ordering::Relaxed)
            .to_le_bytes(),
    );
    let request = PhysicalCheckpointRequest::fuzzy(
        PhysicalCheckpointIdempotencyKey::new(key),
        PhysicalCheckpointDeadline::at(deadline.signal_deadline()),
    );
    let checkpoints = runtime.checkpoints();
    let outcome = checkpoints
        .start_observing(request, wait.interruption.cloned())
        .into_raw();
    Ok(match outcome {
        TransitionOutcome::Success(handle) => match wait.settle(handle)? {
            PhysicalCheckpointOutcome::Completed(checkpoint) => CheckpointProgress::Completed {
                reclaimed: matches!(
                    checkpoint.wal_reclamation(),
                    PhysicalWalReclamationObservation::Reclaimed(report)
                        if report.reclaimed_segments() > 0
                ),
            },
            PhysicalCheckpointOutcome::ProvenNoEffect(_) => CheckpointProgress::ProvenNoEffect,
            PhysicalCheckpointOutcome::Indeterminate(_) => CheckpointProgress::Unavailable,
        },
        TransitionOutcome::Deferred(PhysicalCheckpointStartDeferred::CaptureAlreadyActive) => {
            if let Some(active) = checkpoints.active_capture() {
                wait.settle(active)?;
            }
            CheckpointProgress::Active
        }
        _ => CheckpointProgress::Unavailable,
    })
}

#[cfg(test)]
mod tests;
