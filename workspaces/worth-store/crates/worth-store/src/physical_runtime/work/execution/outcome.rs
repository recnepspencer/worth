use crate::physical_runtime::PhysicalDispatchCompletion;
use worth_store_physical_backend::{
    ArtifactTreeFailure, CompletedArtifactAppend, CompletedArtifactMetadataRead,
    CompletedArtifactNewWrite, CompletedArtifactRangeRead, CompletedArtifactRangeWrite,
    CompletedArtifactTreePublicationEffect, IndeterminateArtifactAppend,
    IndeterminateArtifactNewWrite, IndeterminateArtifactRangeWrite,
    IndeterminateArtifactTreePublicationEffect,
};
#[cfg(feature = "recovery-runtime-owner")]
use worth_store_physical_backend::{
    CompletedRecoveryStagingWrite, IndeterminateRecoveryStagingWrite,
};
use worth_store_physical_format::RecordArtifactFile;

use super::PhysicalPublicationEffect;

mod checkpoint;
mod residency_writeback;
mod wal_reclamation;

pub use checkpoint::CompletedPhysicalCheckpointAction;
pub(in crate::physical_runtime) use checkpoint::IndeterminatePhysicalCheckpointAction;
pub(in crate::physical_runtime) use residency_writeback::PhysicalResidencyWritebackCompletion;
pub use wal_reclamation::CompletedPhysicalWalReclamationAction;
pub(in crate::physical_runtime) use wal_reclamation::IndeterminatePhysicalWalReclamationAction;

/// What an effect's settlement left in the recovery journal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhysicalEffectRecoveryObligation {
    /// The effect settled cleanly; no recovery record fences it.
    Cleared,
    /// The effect's outcome is retained for inspection and its durable
    /// recovery record fences the next reopen.
    Retained,
    /// Retained, but the deferred recovery record of the failed flush could
    /// not be written either: only this runtime fences the effect.
    RetainedWithoutRecord,
}

pub(in crate::physical_runtime) struct PhysicalExecutorDispatch {
    dispatched: super::super::DispatchedPhysicalWork,
    outcome: PhysicalExecutorOutcome,
    recovery: PhysicalEffectRecoveryObligation,
    residency_writeback: Option<PhysicalResidencyWritebackCompletion>,
}

pub struct CompletedPhysicalPublicationEffect {
    physical: CompletedArtifactTreePublicationEffect,
    artifact: RecordArtifactFile,
    effect: PhysicalPublicationEffect,
}

pub(in crate::physical_runtime) struct IndeterminatePhysicalPublicationEffect {
    physical: IndeterminateArtifactTreePublicationEffect,
    artifact: RecordArtifactFile,
    effect: PhysicalPublicationEffect,
}

pub struct CompletedPhysicalWalBarrier {
    physical: CompletedArtifactTreePublicationEffect,
    artifact: worth_store_physical_backend::ArtifactTreeFile,
}

pub(in crate::physical_runtime) struct IndeterminatePhysicalWalBarrier {
    physical: IndeterminateArtifactTreePublicationEffect,
    artifact: worth_store_physical_backend::ArtifactTreeFile,
}

pub(in crate::physical_runtime) enum PhysicalExecutorOutcome {
    InspectionObserved {
        physical: worth_store_physical_backend::ObservedArtifactInspectionRead,
        bytes: Box<[u8]>,
        completion: PhysicalDispatchCompletion,
    },
    InspectionDenied(worth_store_physical_backend::ArtifactTreeFailure),
    DeniedBeforeEffect {
        failure: ArtifactTreeFailure,
    },
    MetadataCompleted {
        physical: CompletedArtifactMetadataRead,
        completion: PhysicalDispatchCompletion,
    },
    ReadCompleted {
        physical: CompletedArtifactRangeRead,
        bytes: Box<[u8]>,
        completion: PhysicalDispatchCompletion,
    },
    WriteCompleted {
        physical: CompletedArtifactRangeWrite,
        completion: PhysicalDispatchCompletion,
    },
    ResidencyWritebackCompleted {
        physical: CompletedArtifactRangeWrite,
        completion: PhysicalDispatchCompletion,
    },
    PublicationCompleted {
        physical: CompletedArtifactRangeWrite,
        completion: PhysicalDispatchCompletion,
    },
    NewArtifactCompleted {
        physical: CompletedArtifactNewWrite,
        coordinate: worth_store_physical_format::RecordFrameCoordinate,
        completion: PhysicalDispatchCompletion,
    },
    #[cfg(feature = "recovery-runtime-owner")]
    RecoveryStagingCompleted {
        physical: CompletedRecoveryStagingWrite,
        completion: PhysicalDispatchCompletion,
    },
    PublicationEffectCompleted {
        physical: CompletedPhysicalPublicationEffect,
        completion: PhysicalDispatchCompletion,
    },
    WalAppendCompleted {
        physical: CompletedArtifactAppend,
        completion: PhysicalDispatchCompletion,
    },
    WalSegmentCreateCompleted {
        physical: CompletedArtifactNewWrite,
        completion: PhysicalDispatchCompletion,
    },
    WalBarrierCompleted {
        physical: CompletedPhysicalWalBarrier,
        completion: PhysicalDispatchCompletion,
    },
    CheckpointCompleted {
        physical: CompletedPhysicalCheckpointAction,
        completion: PhysicalDispatchCompletion,
    },
    WalReclamationCompleted {
        physical: CompletedPhysicalWalReclamationAction,
        completion: PhysicalDispatchCompletion,
    },
    Indeterminate(IndeterminateArtifactRangeWrite),
    NewArtifactIndeterminate {
        physical: IndeterminateArtifactNewWrite,
        coordinate: worth_store_physical_format::RecordFrameCoordinate,
    },
    #[cfg(feature = "recovery-runtime-owner")]
    RecoveryStagingIndeterminate(IndeterminateRecoveryStagingWrite),
    PublicationEffectIndeterminate(IndeterminatePhysicalPublicationEffect),
    WalAppendIndeterminate(IndeterminateArtifactAppend),
    WalSegmentCreateIndeterminate(IndeterminateArtifactNewWrite),
    WalBarrierIndeterminate(IndeterminatePhysicalWalBarrier),
    CheckpointIndeterminate(IndeterminatePhysicalCheckpointAction),
    WalReclamationIndeterminate(IndeterminatePhysicalWalReclamationAction),
}

impl PhysicalEffectRecoveryObligation {
    #[cfg(feature = "certification-test-authority")]
    pub(in crate::physical_runtime) const fn join(self, other: Self) -> Self {
        match (self, other) {
            (Self::RetainedWithoutRecord, _) | (_, Self::RetainedWithoutRecord) => {
                Self::RetainedWithoutRecord
            }
            (Self::Retained, _) | (_, Self::Retained) => Self::Retained,
            (Self::Cleared, Self::Cleared) => Self::Cleared,
        }
    }

    pub(in crate::physical_runtime) const fn is_retained(self) -> bool {
        matches!(self, Self::Retained | Self::RetainedWithoutRecord)
    }
}

impl PhysicalExecutorDispatch {
    pub(in crate::physical_runtime) const fn new(
        dispatched: super::super::DispatchedPhysicalWork,
        outcome: PhysicalExecutorOutcome,
        recovery: PhysicalEffectRecoveryObligation,
    ) -> Self {
        Self {
            dispatched,
            outcome,
            recovery,
            residency_writeback: None,
        }
    }

    pub(in crate::physical_runtime) const fn with_residency_writeback_completion(
        dispatched: super::super::DispatchedPhysicalWork,
        outcome: PhysicalExecutorOutcome,
        recovery: PhysicalEffectRecoveryObligation,
        residency_writeback: PhysicalResidencyWritebackCompletion,
    ) -> Self {
        Self {
            dispatched,
            outcome,
            recovery,
            residency_writeback: Some(residency_writeback),
        }
    }

    #[cfg(feature = "certification-test-authority")]
    pub(in crate::physical_runtime) const fn from_parts(
        dispatched: super::super::DispatchedPhysicalWork,
        outcome: PhysicalExecutorOutcome,
        recovery: PhysicalEffectRecoveryObligation,
        residency_writeback: Option<PhysicalResidencyWritebackCompletion>,
    ) -> Self {
        Self {
            dispatched,
            outcome,
            recovery,
            residency_writeback,
        }
    }

    pub(in crate::physical_runtime) fn into_parts(
        self,
    ) -> (
        super::super::DispatchedPhysicalWork,
        PhysicalExecutorOutcome,
        PhysicalEffectRecoveryObligation,
        Option<PhysicalResidencyWritebackCompletion>,
    ) {
        (
            self.dispatched,
            self.outcome,
            self.recovery,
            self.residency_writeback,
        )
    }
}

impl CompletedPhysicalPublicationEffect {
    pub(in crate::physical_runtime) const fn new(
        physical: CompletedArtifactTreePublicationEffect,
        artifact: RecordArtifactFile,
        effect: PhysicalPublicationEffect,
    ) -> Self {
        Self {
            physical,
            artifact,
            effect,
        }
    }

    pub const fn physical(&self) -> &CompletedArtifactTreePublicationEffect {
        &self.physical
    }

    pub const fn artifact(&self) -> RecordArtifactFile {
        self.artifact
    }

    pub const fn effect(&self) -> PhysicalPublicationEffect {
        self.effect
    }

    pub const fn recovery_target(&self) -> crate::physical_runtime::PhysicalWorkRecoveryTarget {
        publication_recovery_target(self.effect, self.artifact)
    }
}

impl IndeterminatePhysicalPublicationEffect {
    pub(in crate::physical_runtime) const fn new(
        physical: IndeterminateArtifactTreePublicationEffect,
        artifact: RecordArtifactFile,
        effect: PhysicalPublicationEffect,
    ) -> Self {
        Self {
            physical,
            artifact,
            effect,
        }
    }

    pub(in crate::physical_runtime) const fn physical(
        &self,
    ) -> &IndeterminateArtifactTreePublicationEffect {
        &self.physical
    }

    pub(in crate::physical_runtime) const fn artifact(&self) -> RecordArtifactFile {
        self.artifact
    }

    pub(in crate::physical_runtime) const fn effect(&self) -> PhysicalPublicationEffect {
        self.effect
    }

    pub(in crate::physical_runtime) const fn recovery_target(
        &self,
    ) -> crate::physical_runtime::PhysicalWorkRecoveryTarget {
        publication_recovery_target(self.effect, self.artifact)
    }
}

impl CompletedPhysicalWalBarrier {
    pub(in crate::physical_runtime) const fn new(
        physical: CompletedArtifactTreePublicationEffect,
        artifact: worth_store_physical_backend::ArtifactTreeFile,
    ) -> Self {
        Self { physical, artifact }
    }

    pub const fn physical(&self) -> &CompletedArtifactTreePublicationEffect {
        &self.physical
    }

    pub const fn artifact(&self) -> &worth_store_physical_backend::ArtifactTreeFile {
        &self.artifact
    }
}

impl IndeterminatePhysicalWalBarrier {
    pub(in crate::physical_runtime) const fn new(
        physical: IndeterminateArtifactTreePublicationEffect,
        artifact: worth_store_physical_backend::ArtifactTreeFile,
    ) -> Self {
        Self { physical, artifact }
    }

    pub(in crate::physical_runtime) const fn physical(
        &self,
    ) -> &IndeterminateArtifactTreePublicationEffect {
        &self.physical
    }

    pub(in crate::physical_runtime) const fn artifact(
        &self,
    ) -> &worth_store_physical_backend::ArtifactTreeFile {
        &self.artifact
    }
}

const fn publication_recovery_target(
    effect: PhysicalPublicationEffect,
    artifact: RecordArtifactFile,
) -> crate::physical_runtime::PhysicalWorkRecoveryTarget {
    match effect {
        PhysicalPublicationEffect::SynchronizeArtifact => {
            crate::physical_runtime::PhysicalWorkRecoveryTarget::ArtifactFileSynchronization(
                artifact,
            )
        }
        PhysicalPublicationEffect::SynchronizeArtifactParent => {
            crate::physical_runtime::PhysicalWorkRecoveryTarget::ArtifactParentSynchronization(
                artifact,
            )
        }
        PhysicalPublicationEffect::ReplaceCatalog => {
            crate::physical_runtime::PhysicalWorkRecoveryTarget::CatalogReplacement(artifact)
        }
        PhysicalPublicationEffect::SynchronizeRecordFamily => {
            crate::physical_runtime::PhysicalWorkRecoveryTarget::RecordNamespaceSynchronization
        }
        PhysicalPublicationEffect::RemoveArtifact => {
            crate::physical_runtime::PhysicalWorkRecoveryTarget::ArtifactRemoval(artifact)
        }
    }
}
