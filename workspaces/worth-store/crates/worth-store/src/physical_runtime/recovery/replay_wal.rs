use worth_store_physical_format::{
    wal::WalArtifactStoreDenial, PersistedPhysicalRecoveryProjection,
};

use crate::physical_runtime::durability::PersistedPhysicalMutationAttemptBinding;
use crate::physical_runtime::PhysicalWalOpenFailure;

use super::RecoveryFailureKind;

/// Redo carried out of the verified WAL pass while the media owner remains
/// locked. A member keeps its original attempt identity and LSN range.
pub(in crate::physical_runtime) struct RedoMember {
    pub(in crate::physical_runtime) binding: PersistedPhysicalMutationAttemptBinding,
    pub(in crate::physical_runtime) projection: PersistedPhysicalRecoveryProjection,
    pub(in crate::physical_runtime) segment: u64,
    pub(in crate::physical_runtime) offset: u64,
    pub(in crate::physical_runtime) encoded_bytes: u64,
}

#[derive(Default)]
pub(in crate::physical_runtime) struct WalReplay {
    pub(in crate::physical_runtime) base_generation: u64,
    pub(in crate::physical_runtime) location: (u64, u64),
    pub(in crate::physical_runtime) truncated: bool,
    pub(in crate::physical_runtime) removed_segments: u64,
    pub(in crate::physical_runtime) members: Vec<RedoMember>,
    pub(in crate::physical_runtime) replayed_segments: Vec<ArtifactTreeFile>,
    pub(in crate::physical_runtime) repairs: Vec<WalRepair>,
    retained_bytes: u64,
}

pub(in crate::physical_runtime) enum WalRepair {
    Truncate {
        file: ArtifactTreeFile,
        retain_bytes: u64,
    },
    Remove(ArtifactTreeFile),
}

impl WalRepair {
    pub(in crate::physical_runtime) fn apply(
        self,
        tree: &ArtifactTreeMedia<'_>,
    ) -> Result<(), PhysicalWalOpenFailure> {
        match self {
            Self::Truncate { file, retain_bytes } => {
                tree.truncate_file_durably(&file, retain_bytes)
            }
            Self::Remove(file) => tree.remove_file_durably(&file),
        }
        .map_err(PhysicalWalOpenFailure::Media)
    }
}

impl WalReplay {
    pub(super) fn synchronize(
        &mut self,
        tree: &ArtifactTreeMedia<'_>,
    ) -> Result<(), RecoveryFailureKind> {
        for repair in std::mem::take(&mut self.repairs) {
            let remove = matches!(repair, WalRepair::Remove(_));
            repair
                .apply(tree)
                .map_err(|failure| self.failure(failure))?;
            if remove {
                self.removed_segments += 1;
            } else {
                self.truncated = true;
            }
        }
        for file in &self.replayed_segments {
            tree.synchronize_file(file)
                .map_err(|failure| self.failure(PhysicalWalOpenFailure::Media(failure)))?;
        }
        if !self.replayed_segments.is_empty() {
            let directory = worth_store_physical_backend::ArtifactTreeDirectory::families()
                .child("wal")
                .expect("portable WAL directory");
            tree.synchronize_directory(&directory)
                .map_err(|failure| self.failure(PhysicalWalOpenFailure::Media(failure)))?;
        }
        Ok(())
    }

    pub(in crate::physical_runtime) const fn retained_bytes(&self) -> u64 {
        self.retained_bytes
    }

    pub(in crate::physical_runtime) fn push(
        &mut self,
        member: RedoMember,
        retained_bytes: u64,
    ) -> Result<(), PhysicalWalOpenFailure> {
        self.members
            .try_reserve(1)
            .map_err(|_| PhysicalWalOpenFailure::ReopenAllocationRejected)?;
        self.retained_bytes = self
            .retained_bytes
            .checked_add(retained_bytes)
            .ok_or(PhysicalWalOpenFailure::CounterOverflow)?;
        self.members.push(member);
        Ok(())
    }

    pub(super) fn failure(&self, failure: PhysicalWalOpenFailure) -> RecoveryFailureKind {
        use PhysicalWalOpenFailure as Wal;
        match failure {
            Wal::SegmentInspection(WalArtifactStoreDenial::UnsupportedStoreFormatVersion {
                found,
                supported,
            }) => RecoveryFailureKind::UnsupportedFormatVersion {
                found: u32::from(found),
                supported,
            },
            Wal::SegmentByteLimitExceeded { admitted, observed } => {
                RecoveryFailureKind::ResourceLimitExceeded {
                    limit: "WAL segment bytes",
                    observed,
                    cap: admitted,
                }
            }
            Wal::ReopenAllocationLimitExceeded { admitted, required } => {
                RecoveryFailureKind::ResourceLimitExceeded {
                    limit: "WAL recovery allocation",
                    observed: required,
                    cap: admitted,
                }
            }
            Wal::Media(failure) => RecoveryFailureKind::MediaIoError {
                op: "open WAL",
                detail: format!("{failure:?}"),
            },
            other => RecoveryFailureKind::CorruptWalTail {
                segment_id: self.location.0,
                offset: self.location.1,
                detail: format!("{other:?}"),
            },
        }
    }
}
use worth_store_physical_backend::{ArtifactTreeFile, ArtifactTreeMedia};
