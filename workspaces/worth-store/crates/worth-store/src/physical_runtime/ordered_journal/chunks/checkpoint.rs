//! Reclaim provisional chunk redo without advancing the journal.
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use worth_execution::ExecutionInterruptionView;

use crate::physical_runtime::anchored_publication::retention::{
    reclaim_before_write, CaptureWait, ReclamationFailure,
};
use crate::physical_runtime::{
    OrderedJournalBundleFailure as Failure, PhysicalCheckpointDeadline,
    PhysicalCheckpointIdempotencyKey, PhysicalCheckpointRequest, PhysicalMutationDeadline,
    ServingPhysicalRuntime,
};

pub(super) fn reclaim_if_due(
    runtime: &ServingPhysicalRuntime,
    deadline: PhysicalMutationDeadline,
    interruption: Option<&Arc<ExecutionInterruptionView>>,
) -> Result<(), Failure> {
    reclaim_before_write(
        runtime,
        deadline,
        interruption,
        CaptureWait::JournalChunk,
        |deadline| {
            // A retry first admits a fresh checkpoint; an old fate cannot reclaim this prefix.
            static CHECKPOINT_ATTEMPT: AtomicU64 = AtomicU64::new(1);
            let mut key = [0_u8; 32];
            key[..8].copy_from_slice(b"ojchunk1");
            key[8..16].copy_from_slice(&runtime.runtime_identity().get().to_le_bytes());
            key[16..24].copy_from_slice(
                &CHECKPOINT_ATTEMPT
                    .fetch_add(1, Ordering::Relaxed)
                    .to_le_bytes(),
            );
            PhysicalCheckpointRequest::fuzzy(
                PhysicalCheckpointIdempotencyKey::new(key),
                PhysicalCheckpointDeadline::at(deadline.signal_deadline()),
            )
        },
    )
    .map_err(|failure| match failure {
        ReclamationFailure::Interrupted(stop) => Failure::OriginalRequestStopped(stop),
        ReclamationFailure::Unavailable(_) => Failure::ChunkCheckpoint,
    })
}
