//! The newest completed Store checkpoint this runtime retains as a retirement
//! covering witness across reclaim passes.
//!
//! Retirement deletes a displaced artifact only under a completed checkpoint
//! whose captured root is past the artifact's source root
//! (`checkpoint_covers`). That relation depends only on the captured root
//! generation, and a completed checkpoint stays completed: the recovery basis
//! only advances, so a witness that covered an artifact covers it under every
//! later basis. A reclaim slice therefore starts from the witness the round's
//! maintenance checkpoint (or the previous slice) left, instead of completing
//! a fresh checkpoint the witness already makes redundant; a claim it does not
//! cover still completes a fresh one. `specs/lean/sealed_repack_wal_first`
//! proves the pass sound and the round bound.

use std::sync::Mutex;

use super::RecordPublicationDirector;
use crate::physical_runtime::CompletedPhysicalCheckpoint;

#[derive(Debug, Default)]
pub(super) struct RetainedCoveringCheckpoint(Mutex<Option<CompletedPhysicalCheckpoint>>);

impl RetainedCoveringCheckpoint {
    /// Keeps `completed` unless the held witness captured a newer root: a
    /// late older checkpoint never replaces a newer witness.
    pub(super) fn retain(&self, completed: &CompletedPhysicalCheckpoint) {
        let mut held = self
            .0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if held
            .as_ref()
            .is_none_or(|witness| captured(witness) < captured(completed))
        {
            *held = Some(completed.clone());
        }
    }

    /// The held witness, if any.
    pub(super) fn witness(&self) -> Option<CompletedPhysicalCheckpoint> {
        self.0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }
}

impl RecordPublicationDirector {
    /// Retains `completed` as the covering witness later passes start from.
    pub(in crate::physical_runtime) fn retain_covering_checkpoint(
        &self,
        completed: &CompletedPhysicalCheckpoint,
    ) {
        self.covering_witness.retain(completed);
    }
}

fn captured(completed: &CompletedPhysicalCheckpoint) -> u64 {
    completed.basis().source().root().generation()
}
