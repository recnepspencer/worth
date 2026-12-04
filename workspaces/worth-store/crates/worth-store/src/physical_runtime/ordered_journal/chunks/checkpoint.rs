//! Reclaim the redo of durable provisional records without advancing the journal.
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use worth_execution::ExecutionInterruptionView;
use worth_proof::TransitionOutcome;

use crate::physical_runtime::{
    OrderedJournalBundleFailure as Failure, PhysicalCheckpointDeadline,
    PhysicalCheckpointIdempotencyKey, PhysicalCheckpointOutcome, PhysicalCheckpointRequest,
    PhysicalMutationDeadline, PhysicalWalReclamationObservation, ServingPhysicalRuntime,
};

pub(super) fn reclaim_if_due(
    runtime: &ServingPhysicalRuntime,
    deadline: PhysicalMutationDeadline,
    interruption: Option<&Arc<ExecutionInterruptionView>>,
) -> Result<(), Failure> {
    if !runtime.physical_retention_checkpoint_due() {
        return Ok(());
    }
    if let Some(view) = interruption {
        view.check_live().map_err(Failure::OriginalRequestStopped)?;
    }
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
    let TransitionOutcome::Success(handle) = runtime
        .checkpoints()
        .start_observing(request, interruption.cloned())
        .into_raw()
    else {
        return Err(Failure::ChunkCheckpoint);
    };
    if let PhysicalCheckpointOutcome::Completed(checkpoint) = handle.wait()
        && let PhysicalWalReclamationObservation::Reclaimed(report) = checkpoint.wal_reclamation()
        && report.reclaimed_segments() > 0
    {
        return Ok(());
    }
    Err(Failure::ChunkCheckpoint)
}
