//! The route a ready physical work item takes to the instance executor.
use worth_store_physical_backend::{BackendCapabilityKind, CapabilityEvidenceClass};

use crate::physical_runtime::executor::IoLane;
use crate::physical_runtime::work::{
    PhysicalWorkIntent, PhysicalWorkOperationFamily, PhysicalWorkPressureClass,
};

/// Where one ready work item waits and which backend capability its media
/// call relies on. Every route admits only the operations it can carry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhysicalDispatchRoute {
    /// One canonical record frame read.
    RecordRead,
    /// One artifact metadata read.
    RecordMetadata,
    /// One record frame write or publication write.
    RecordWrite,
    /// One WAL frame append.
    WalAppend,
    /// One WAL durability barrier.
    WalBarrier,
    /// Writing a candidate root's artifact.
    RootCandidateMaterialization,
    /// Synchronizing a candidate root's artifact.
    RootCandidateSync,
    /// Replacing the root catalog by durable rename.
    RootCatalogReplacement,
    /// Synchronizing the root namespace directory.
    RootNamespaceSync,
    /// Background maintenance of one family.
    Background(PhysicalBackgroundFamily),
}

/// The maintenance families that run in the executor's background lane.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhysicalBackgroundFamily {
    Checkpoint,
    WalReclamation,
    Scrub,
    Compaction,
    Rebuild,
    BlobIngest,
    BlobMovement,
    BlobReclaim,
}

/// The backend capability a route's media call relies on, and the evidence
/// the qualified media must hold for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::physical_runtime) enum PhysicalBackendRequirement {
    BufferedFile,
    Fsync,
    DirectorySync,
    DurableRename,
}

impl PhysicalDispatchRoute {
    pub(in crate::physical_runtime) const fn lane(self) -> IoLane {
        match self {
            Self::RecordRead | Self::RecordMetadata => IoLane::ForegroundRead,
            Self::Background(_) => IoLane::BackgroundMaintenance,
            Self::RecordWrite
            | Self::WalAppend
            | Self::WalBarrier
            | Self::RootCandidateMaterialization
            | Self::RootCandidateSync
            | Self::RootCatalogReplacement
            | Self::RootNamespaceSync => IoLane::ForegroundCommit,
        }
    }

    pub(in crate::physical_runtime) const fn requirement(self) -> PhysicalBackendRequirement {
        match self {
            Self::WalBarrier
            | Self::RootCandidateSync
            | Self::Background(
                PhysicalBackgroundFamily::Checkpoint | PhysicalBackgroundFamily::WalReclamation,
            ) => PhysicalBackendRequirement::Fsync,
            Self::RootCatalogReplacement => PhysicalBackendRequirement::DurableRename,
            Self::RootNamespaceSync => PhysicalBackendRequirement::DirectorySync,
            Self::RecordRead
            | Self::RecordMetadata
            | Self::RecordWrite
            | Self::WalAppend
            | Self::RootCandidateMaterialization
            | Self::Background(_) => PhysicalBackendRequirement::BufferedFile,
        }
    }

    pub(in crate::physical_runtime) const fn pressure(self) -> PhysicalWorkPressureClass {
        match self {
            Self::RecordRead | Self::RecordMetadata => {
                PhysicalWorkPressureClass::ForegroundInternalRead
            }
            Self::RecordWrite
            | Self::WalAppend
            | Self::WalBarrier
            | Self::RootCandidateMaterialization
            | Self::RootCandidateSync
            | Self::RootCatalogReplacement
            | Self::RootNamespaceSync => PhysicalWorkPressureClass::ForegroundMutation,
            Self::Background(family) => family.pressure(),
        }
    }

    /// Whether `intent`'s declared operation can travel this route.
    pub(in crate::physical_runtime) fn carries(self, intent: &PhysicalWorkIntent) -> bool {
        use PhysicalWorkOperationFamily as Family;
        let operation = intent.operation();
        match self {
            Self::RecordRead => operation == Family::ArtifactRangeRead,
            Self::RecordMetadata => operation == Family::ArtifactMetadataRead,
            Self::RecordWrite => matches!(
                operation,
                Family::ArtifactRangeWrite | Family::ArtifactPublication
            ),
            Self::WalAppend => operation == Family::WalAppend,
            Self::WalBarrier => operation == Family::DurabilityBarrier,
            Self::RootCandidateMaterialization
            | Self::RootCandidateSync
            | Self::RootCatalogReplacement
            | Self::RootNamespaceSync => operation == Family::RootPublication,
            Self::Background(family) => family.carries(intent),
        }
    }

    /// A stable tag recorded in the backend binding of this route's effect.
    pub(super) const fn tag(self) -> u8 {
        match self {
            Self::RecordRead => 16,
            Self::RecordMetadata => 17,
            Self::RecordWrite => 14,
            Self::WalAppend => 18,
            Self::WalBarrier => 13,
            Self::RootCandidateMaterialization
            | Self::RootCandidateSync
            | Self::RootCatalogReplacement
            | Self::RootNamespaceSync => 19,
            Self::Background(family) => 40 + family as u8,
        }
    }
}

impl PhysicalBackgroundFamily {
    const fn pressure(self) -> PhysicalWorkPressureClass {
        match self {
            Self::Checkpoint | Self::WalReclamation => {
                PhysicalWorkPressureClass::BackgroundCheckpoint
            }
            Self::Scrub => PhysicalWorkPressureClass::BackgroundScrub,
            Self::Compaction => PhysicalWorkPressureClass::BackgroundCompaction,
            Self::Rebuild => PhysicalWorkPressureClass::BackgroundRebuild,
            Self::BlobIngest => PhysicalWorkPressureClass::BackgroundBlobIngest,
            Self::BlobMovement => PhysicalWorkPressureClass::BackgroundBlobMovement,
            Self::BlobReclaim => PhysicalWorkPressureClass::BackgroundBlobReclaim,
        }
    }

    fn carries(self, intent: &PhysicalWorkIntent) -> bool {
        use PhysicalWorkOperationFamily as Family;
        let scope = intent.scope();
        match (self, intent.operation()) {
            (Self::Checkpoint, Family::CheckpointCapture)
            | (Self::WalReclamation, Family::WalReclamation)
            | (
                Self::Compaction | Self::BlobIngest | Self::BlobMovement | Self::BlobReclaim,
                Family::ArtifactPublication,
            ) => true,
            (Self::Scrub | Self::Rebuild, Family::ArtifactRangeRead) => {
                scope.coordinates().len() == 1 || scope.inspection_target().is_some()
            }
            (Self::Scrub | Self::Rebuild, Family::ArtifactMetadataRead) => {
                scope.artifact_target().is_some()
            }
            _ => false,
        }
    }
}

impl PhysicalBackendRequirement {
    pub(in crate::physical_runtime) const fn capability_kind(self) -> BackendCapabilityKind {
        match self {
            Self::BufferedFile => BackendCapabilityKind::BufferedFile,
            Self::Fsync => BackendCapabilityKind::Fsync,
            Self::DirectorySync => BackendCapabilityKind::DirectorySync,
            Self::DurableRename => BackendCapabilityKind::DurableRename,
        }
    }

    pub(in crate::physical_runtime) const fn required_evidence(self) -> CapabilityEvidenceClass {
        match self {
            Self::BufferedFile => CapabilityEvidenceClass::DeclaredByConfig,
            Self::Fsync | Self::DirectorySync | Self::DurableRename => {
                CapabilityEvidenceClass::EstablishedByFilesystemAdmission
            }
        }
    }

    /// A stable tag recorded in the backend binding of an effect relying on
    /// this capability.
    pub(super) const fn tag(self) -> u8 {
        match self {
            Self::BufferedFile => 1,
            Self::Fsync => 9,
            Self::DirectorySync => 10,
            Self::DurableRename => 11,
        }
    }
}
