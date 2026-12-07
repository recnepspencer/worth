use sha2::Digest;
use worth_store_physical_backend::{
    ArtifactTreeFailure, CompletedArtifactTreePublicationEffect, CompletedRecoveryStagingWrite,
    IndeterminateArtifactTreePublicationEffect, IndeterminateRecoveryStagingWrite,
};
use worth_store_physical_format::RecordArtifactFile;

use super::{
    PerformedRecoveryPhysicalEffect, PhysicalRecoveryCoordination,
    RecoveryStagingSynchronizationAction, RecoveryStagingWriteAction,
};

mod execution;
mod resident_storage;

pub struct PhysicalRecoveryStagingCommand<'bytes> {
    ordinal: u64,
    plan: [u8; 32],
    staging_generation: u64,
    artifact: RecordArtifactFile,
    offset: u64,
    bytes: &'bytes [u8],
    payload_digest: [u8; 32],
}

pub enum PhysicalRecoveryStagingMaterialization {
    Created(PerformedRecoveryPhysicalEffect<RecoveryStagingWriteAction>),
    RangeWritten(PerformedRecoveryPhysicalEffect<RecoveryStagingWriteAction>),
    AlreadyMaterialized(CompletedRecoveryStagingWrite),
    CompletedFromExactPrefix(PerformedRecoveryPhysicalEffect<RecoveryStagingWriteAction>),
}

pub enum PhysicalRecoveryStagingMaterializationEvidence {
    Performed(PhysicalRecoveryStagingMaterialization),
    PhysicallyCompleted(CompletedRecoveryStagingWrite),
}

pub struct CompletedPhysicalRecoveryStagingCommand {
    materialization: PhysicalRecoveryStagingMaterialization,
    synchronization: PerformedRecoveryPhysicalEffect<RecoveryStagingSynchronizationAction>,
}

pub enum PhysicalRecoveryStagingCommandOutcome {
    Completed(CompletedPhysicalRecoveryStagingCommand),
    DeniedBeforeEffect(PhysicalRecoveryStagingCommandDenial),
    Indeterminate(PhysicalRecoveryStagingCommandIndeterminate),
}

pub struct PhysicalRecoveryStagingCommandDenial {
    stage: PhysicalRecoveryStagingCommandStage,
    denial: PhysicalRecoveryStagingCommandDenialKind,
    materialization: Option<PhysicalRecoveryStagingMaterialization>,
    completion: Option<crate::physical_runtime::PhysicalWorkCompletionPosture>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhysicalRecoveryStagingCommandDenialKind {
    Submission,
    PreEffect(crate::physical_runtime::PhysicalWorkPreEffectDenial),
    Dispatch(crate::physical_runtime::PhysicalDispatchDenial),
    Media(ArtifactTreeFailure),
}

pub enum PhysicalRecoveryStagingCommandIndeterminate {
    Materialization {
        physical: IndeterminateRecoveryStagingWrite,
        completion: Option<crate::physical_runtime::PhysicalWorkCompletionPosture>,
    },
    Synchronization {
        physical: IndeterminateArtifactTreePublicationEffect,
        materialization: PhysicalRecoveryStagingMaterialization,
        completion: Option<crate::physical_runtime::PhysicalWorkCompletionPosture>,
    },
    Dispatch {
        stage: PhysicalRecoveryStagingCommandStage,
        materialization: Option<PhysicalRecoveryStagingMaterializationEvidence>,
        synchronization: Option<CompletedArtifactTreePublicationEffect>,
        posture: crate::physical_runtime::PhysicalWorkCompletionPosture,
    },
    Yieldpoint {
        stage: PhysicalRecoveryStagingCommandStage,
        materialization: Option<PhysicalRecoveryStagingMaterializationEvidence>,
        synchronization: Option<CompletedArtifactTreePublicationEffect>,
        wait: crate::physical_runtime::PhysicalRecoveryYieldpointWaitResult,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhysicalRecoveryStagingCommandStage {
    Materialization,
    Synchronization,
}

impl<'bytes> PhysicalRecoveryStagingCommand<'bytes> {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        ordinal: u64,
        plan: [u8; 32],
        staging_generation: u64,
        artifact: RecordArtifactFile,
        offset: u64,
        bytes: &'bytes [u8],
        payload_digest: [u8; 32],
    ) -> Option<Self> {
        (!bytes.is_empty()
            && staging_generation != 0
            && (offset == 0 || matches!(artifact, RecordArtifactFile::ExtentArena { .. }))
            && sha2::Sha256::digest(bytes).as_slice() == payload_digest)
            .then_some(Self {
                ordinal,
                plan,
                staging_generation,
                artifact,
                offset,
                bytes,
                payload_digest,
            })
    }
}

impl PhysicalRecoveryCoordination {
    pub fn execute_staging_command(
        &self,
        media: &worth_store_physical_backend::AdmittedRecoveryFilesystemMedia,
        command: PhysicalRecoveryStagingCommand<'_>,
    ) -> PhysicalRecoveryStagingCommandOutcome {
        execution::execute(self, media, command)
    }
}

impl CompletedPhysicalRecoveryStagingCommand {
    pub(super) const fn new(
        materialization: PhysicalRecoveryStagingMaterialization,
        synchronization: PerformedRecoveryPhysicalEffect<RecoveryStagingSynchronizationAction>,
    ) -> Self {
        Self {
            materialization,
            synchronization,
        }
    }
    pub const fn materialization(&self) -> &PhysicalRecoveryStagingMaterialization {
        &self.materialization
    }
    pub const fn synchronization(
        &self,
    ) -> &PerformedRecoveryPhysicalEffect<RecoveryStagingSynchronizationAction> {
        &self.synchronization
    }
}

impl PhysicalRecoveryStagingCommandDenial {
    pub(super) const fn new(
        stage: PhysicalRecoveryStagingCommandStage,
        denial: PhysicalRecoveryStagingCommandDenialKind,
        materialization: Option<PhysicalRecoveryStagingMaterialization>,
        completion: Option<crate::physical_runtime::PhysicalWorkCompletionPosture>,
    ) -> Self {
        Self {
            stage,
            denial,
            materialization,
            completion,
        }
    }
    pub const fn stage(&self) -> PhysicalRecoveryStagingCommandStage {
        self.stage
    }
    pub const fn denial(&self) -> PhysicalRecoveryStagingCommandDenialKind {
        self.denial
    }
    pub const fn materialization(&self) -> Option<&PhysicalRecoveryStagingMaterialization> {
        self.materialization.as_ref()
    }
    pub const fn completion_posture(
        &self,
    ) -> Option<crate::physical_runtime::PhysicalWorkCompletionPosture> {
        self.completion
    }
}

impl PhysicalRecoveryStagingCommandIndeterminate {
    pub const fn completion_posture(
        &self,
    ) -> Option<crate::physical_runtime::PhysicalWorkCompletionPosture> {
        match self {
            Self::Materialization { completion, .. } | Self::Synchronization { completion, .. } => {
                *completion
            }
            Self::Dispatch { posture, .. } => Some(*posture),
            Self::Yieldpoint { .. } => {
                Some(crate::physical_runtime::PhysicalWorkCompletionPosture::Bound)
            }
        }
    }
}

impl PhysicalRecoveryStagingMaterialization {
    pub fn physical(&self) -> &CompletedRecoveryStagingWrite {
        match self {
            Self::Created(performed)
            | Self::RangeWritten(performed)
            | Self::CompletedFromExactPrefix(performed) => match performed.occurrence() {
                super::RecoveryPhysicalEffectOccurrence::StagingWrite(occurrence) => {
                    occurrence.physical()
                }
                _ => unreachable!("staging-write evidence has its exact action"),
            },
            Self::AlreadyMaterialized(physical) => physical,
        }
    }
}

impl PhysicalRecoveryStagingMaterializationEvidence {
    pub fn physical(&self) -> &CompletedRecoveryStagingWrite {
        match self {
            Self::Performed(materialization) => materialization.physical(),
            Self::PhysicallyCompleted(physical) => physical,
        }
    }

    pub const fn is_performed(&self) -> bool {
        matches!(self, Self::Performed(_))
    }
}
