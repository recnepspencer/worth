//! Adjudication against the checkpoint selected under the exclusive media lease.

use worth_store_physical_backend::{ArtifactTreeDirectory, QualifiedFilesystemMedia};

use crate::physical_runtime::PhysicalCheckpointRecoveryAction;

use super::{cleanup_orphans, RecoveryFailureKind};

#[derive(Clone, Copy)]
pub(super) enum CheckpointSettlement {
    DiscardUnselectedCandidate,
    SynchronizeSelectedPublication,
}

impl CheckpointSettlement {
    pub(super) fn adjudicate(
        selected: u64,
        sequence: u64,
        action: PhysicalCheckpointRecoveryAction,
    ) -> Option<Self> {
        if selected.checked_add(1) == Some(sequence) {
            return Some(Self::DiscardUnselectedCandidate);
        }
        (selected != 0
            && sequence == selected
            && action != PhysicalCheckpointRecoveryAction::RemoveCandidate)
            .then_some(Self::SynchronizeSelectedPublication)
    }
}

/// Only the next candidate can collide with the next checkpoint attempt.
pub(super) fn discard_unselected_candidate(
    media: &QualifiedFilesystemMedia,
    selected: u64,
    settle_absence: bool,
    removed: &mut u64,
) -> Result<(), RecoveryFailureKind> {
    let Some(sequence) = selected.checked_add(1) else {
        return Ok(());
    };
    let tree = media.artifact_tree();
    let staging = ArtifactTreeDirectory::staging();
    let candidate = staging
        .file(format!("checkpoint-{sequence:016x}.candidate"))
        .expect("canonical checkpoint candidate name is portable");
    if tree.file_exists(&candidate).map_err(|error| {
        RecoveryFailureKind::media("observe unselected checkpoint candidate", error)
    })? {
        cleanup_orphans::remove(media, vec![candidate], removed)?;
    } else if settle_absence {
        // A preceding attempt can stop after unlink and before the
        // parent barrier. Complete it even when the slot is empty.
        tree.synchronize_directory(&staging)
            .map_err(|error| RecoveryFailureKind::media("synchronize checkpoint staging", error))?;
    }
    Ok(())
}

pub(super) fn synchronize_selected_publication(
    media: &QualifiedFilesystemMedia,
) -> Result<(), RecoveryFailureKind> {
    // Replacement follows synchronization of the candidate bytes.
    // The selected checkpoint was admitted under this same lease.
    media
        .artifact_tree()
        .synchronize_directory(&ArtifactTreeDirectory::families())
        .map_err(|error| RecoveryFailureKind::media("synchronize selected checkpoint", error))
}
