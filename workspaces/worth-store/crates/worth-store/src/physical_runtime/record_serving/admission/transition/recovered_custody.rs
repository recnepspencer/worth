//! Gate serving on the selected checkpoint and its recovery custody.

use crate::physical_runtime::{
    durability::CheckpointCustodyCandidate,
    record_serving::{RecordBootstrapDenial, RecordServingState},
    recovery::RecoveryOpen,
};

pub(super) fn validate(
    clean: CheckpointCustodyCandidate,
    state: &RecordServingState,
    recovery: Option<&RecoveryOpen>,
) -> Result<(), RecordBootstrapDenial> {
    let restored_tier = recovery
        .and_then(|open| open.release_checkpoint.as_ref())
        .is_some_and(|checkpoint| checkpoint.tier.is_some());
    if (state.current_root.tier_epoch_anchor().is_some()
        && !clean.requires_clean_custody()
        && !restored_tier)
        || (recovery.is_none() && state.current_root.release_custody_head_root().is_some())
    {
        Err(RecordBootstrapDenial::RecoveredCheckpointCustodyMismatch)
    } else {
        Ok(())
    }
}
