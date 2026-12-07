//! The Store checkpoint a releasing replacement stands on.
//!
//! Recovery proves a released record's older WAL images historical drops by
//! walking the ordered root history from a durable Store checkpoint to the
//! selected root, exactly as for a derived-directory retirement. A
//! replacement that releases records therefore first completes a fuzzy Store
//! checkpoint, before its first member batch, so that walk always has a basis
//! and spans only this publication's steps and later ones. A checkpoint that
//! does not complete refuses the publication with no effect. The checkpoint
//! runs within the publication's own deadline and observes its interruption,
//! so a cancelled or expired caller never waits on it.

use std::sync::atomic::{AtomicU64, Ordering};

use super::super::AnchoredRecordName;
use super::AnchoredRecordPublicationFailure as Failure;
use crate::physical_runtime::{
    PhysicalCheckpointDeadline, PhysicalCheckpointIdempotencyKey, PhysicalCheckpointOutcome,
    PhysicalCheckpointRequest, PhysicalMutationDeadline, ServingPhysicalRuntime,
};
use worth_proof::TransitionOutcome;

pub(super) fn establish(
    runtime: &ServingPhysicalRuntime,
    name: AnchoredRecordName,
    target: u64,
    deadline: PhysicalMutationDeadline,
    interruption: Option<&std::sync::Arc<worth_execution::ExecutionInterruptionView>>,
) -> Result<(), Failure> {
    if runtime
        .checkpoints()
        .has_durable_checkpoint_at_current_root()
    {
        return Ok(());
    }
    let start = runtime
        .checkpoints()
        .start_observing(request(name, target, deadline), interruption.cloned());
    match start.into_raw() {
        TransitionOutcome::Success(handle) => match handle.wait() {
            PhysicalCheckpointOutcome::Completed(_) => Ok(()),
            _ => Err(Failure::ReleaseBasisUnavailable),
        },
        _ => Err(Failure::ReleaseBasisUnavailable),
    }
}

/// Creates a fresh physical checkpoint request for an anchored publication.
pub(super) fn request(
    name: AnchoredRecordName,
    target: u64,
    deadline: PhysicalMutationDeadline,
) -> PhysicalCheckpointRequest {
    // A retry after a failed checkpoint must not replay that checkpoint's fate.
    static ATTEMPT: AtomicU64 = AtomicU64::new(1);
    let attempt = ATTEMPT.fetch_add(1, Ordering::Relaxed);
    let mut key = [0u8; 32];
    key[..8].copy_from_slice(b"anchrel1");
    key[8..16].copy_from_slice(&target.to_le_bytes());
    key[16..24].copy_from_slice(&attempt.to_le_bytes());
    let label = name.as_str().as_bytes();
    let take = label.len().min(8);
    key[24..24 + take].copy_from_slice(&label[..take]);
    PhysicalCheckpointRequest::fuzzy(
        PhysicalCheckpointIdempotencyKey::new(key),
        PhysicalCheckpointDeadline::at(deadline.signal_deadline()),
    )
}
