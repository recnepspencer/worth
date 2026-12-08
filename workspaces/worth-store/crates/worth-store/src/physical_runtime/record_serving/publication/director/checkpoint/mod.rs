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

pub(super) mod publication_retention;
pub(super) mod selected_manifest_pins;

use super::RecordPublicationDirector;
use crate::physical_runtime::CompletedPhysicalCheckpoint;
use std::sync::Mutex;

use crate::physical_runtime::durability::{
    CheckpointCustodyDenial, NamespaceDurableCheckpointPublication,
    SelectedCheckpointCustodySnapshot,
};

#[derive(Default)]
pub(super) struct CheckpointCoordinator {
    selected_pin_carry: Mutex<Option<selected_manifest_pins::CarriedManifestRoster>>,
    covering_witness: Mutex<Option<CompletedPhysicalCheckpoint>>,
}

impl RecordPublicationDirector {
    /// Retains `completed` as the covering witness later passes start from.
    pub(in crate::physical_runtime) fn retain_covering_checkpoint(
        &self,
        completed: &CompletedPhysicalCheckpoint,
    ) {
        self.checkpoints.retain_covering(completed);
    }
    pub(in crate::physical_runtime) fn checkpoint_custody_snapshot(
        &self,
        checkpoint: worth_store_physical_format::PhysicalCheckpointIdentity,
    ) -> Result<SelectedCheckpointCustodySnapshot, CheckpointCustodyDenial> {
        self.roots
            .root_owner
            .checkpoint_custody_snapshot(checkpoint, self.roots.format.declaration())
    }

    pub(in crate::physical_runtime) fn commit_selected_checkpoint_custody(
        &self,
        publication: &NamespaceDurableCheckpointPublication,
    ) -> Result<(), CheckpointCustodyDenial> {
        self.roots
            .root_owner
            .commit_selected_checkpoint_custody(publication)
    }
}

fn captured(completed: &CompletedPhysicalCheckpoint) -> u64 {
    completed.basis().source().root().generation()
}

impl CheckpointCoordinator {
    pub(super) fn retain_covering(&self, completed: &CompletedPhysicalCheckpoint) {
        let mut held = self
            .covering_witness
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if held
            .as_ref()
            .is_none_or(|witness| captured(witness) < captured(completed))
        {
            *held = Some(completed.clone());
        }
    }

    pub(super) fn covering(&self) -> Option<CompletedPhysicalCheckpoint> {
        self.covering_witness
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    pub(super) fn retention_due(&self, roots: &super::root_state::RootStateOwner) -> bool {
        let (charged, limit) = roots.root_owner.publication_admission().growth_usage();
        charged.saturating_mul(2) >= limit && roots.wal.has_reclaimable_closed_prefix()
    }
}
