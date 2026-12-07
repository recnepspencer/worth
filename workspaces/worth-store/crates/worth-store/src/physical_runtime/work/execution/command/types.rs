use super::checkpoint::PhysicalCheckpointCommandPayload;
use worth_store_buffer_pool::PhysicalWritebackClaim;
use worth_store_physical_format::wal_frame::EncodedWalFrameV1;
use worth_store_physical_format::RecordFrameCoordinate;

use super::super::super::{PhysicalWorkOperationFamily, ResourceAdmittedPhysicalWork};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhysicalExecutorCommandDenial {
    OperationFamilyMismatch,
    ExactCommandRequiresOneRange,
    PayloadLengthMismatch,
    RetirementRemovalRequiresClaim,
    ArtifactCommandRequiresArtifactScope,
    WalAppendCommandRequiresWalScope,
    WalSegmentCreateCommandRequiresWalScope,
    WalBarrierCommandRequiresWalScope,
    CheckpointCommandRequiresCheckpointScope,
    CheckpointPayloadPostureMismatch,
    WalReclamationCommandRequiresWalScope,
    RootPublicationCommandRequiresRootScope,
}

pub enum PhysicalExecutorCommand {
    Inspection(PhysicalInspectionExecutorCommand),
    Metadata(PhysicalMetadataExecutorCommand),
    Read(PhysicalReadExecutorCommand),
    ExactWrite(PhysicalWriteExecutorCommand),
    Publication(PhysicalWriteExecutorCommand),
    NewArtifact(PhysicalWriteExecutorCommand),
    PublicationEffect(PhysicalPublicationExecutorCommand),
    RootPublicationEffect(PhysicalPublicationExecutorCommand),
    ResidencyWriteback(PhysicalResidencyWritebackExecutorCommand),
    WalSegmentCreate(PhysicalWalSegmentCreateExecutorCommand),
    WalAppend(PhysicalWalAppendExecutorCommand),
    WalBarrier(PhysicalWalBarrierExecutorCommand),
    Checkpoint(PhysicalCheckpointExecutorCommand),
    WalReclamation(PhysicalWalReclamationExecutorCommand),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhysicalPublicationEffect {
    SynchronizeArtifact,
    SynchronizeArtifactParent,
    ReplaceCatalog,
    SynchronizeRecordFamily,
    RemoveArtifact,
}

pub struct PhysicalMetadataExecutorCommand {
    pub(in crate::physical_runtime) work: ResourceAdmittedPhysicalWork,
    pub(in crate::physical_runtime) artifact: worth_store_physical_format::RecordArtifactFile,
}

pub struct PhysicalReadExecutorCommand {
    pub(in crate::physical_runtime) work: ResourceAdmittedPhysicalWork,
    pub(in crate::physical_runtime) coordinate: RecordFrameCoordinate,
    pub(in crate::physical_runtime) destination: Box<[u8]>,
}

pub struct PhysicalInspectionExecutorCommand {
    pub(in crate::physical_runtime) work: ResourceAdmittedPhysicalWork,
    pub(in crate::physical_runtime) range: worth_store_physical_format::PhysicalArtifactReadRange,
    pub(in crate::physical_runtime) destination: Box<[u8]>,
}

pub struct PhysicalWriteExecutorCommand {
    pub(in crate::physical_runtime) extent_allocation:
        Option<crate::physical_runtime::record_serving::arena::UnreachedExtentAllocation>,
    pub(in crate::physical_runtime) retirement_retry:
        Option<crate::physical_runtime::record_serving::RetirementCandidateRetryScope>,
    pub(in crate::physical_runtime) work: ResourceAdmittedPhysicalWork,
    pub(in crate::physical_runtime) coordinate: RecordFrameCoordinate,
    pub(in crate::physical_runtime) payload: Box<[u8]>,
    pub(in crate::physical_runtime) payload_digest: [u8; 32],
}

pub struct PhysicalResidencyWritebackExecutorCommand {
    pub(in crate::physical_runtime) work: ResourceAdmittedPhysicalWork,
    pub(in crate::physical_runtime) claim: PhysicalWritebackClaim,
    pub(in crate::physical_runtime) declaration:
        worth_store_buffer_pool::BufferPoolWritebackQueueExecutionDeclaration,
}

pub struct PhysicalPublicationExecutorCommand {
    pub(in crate::physical_runtime) work: ResourceAdmittedPhysicalWork,
    pub(in crate::physical_runtime) artifact: worth_store_physical_format::RecordArtifactFile,
    pub(in crate::physical_runtime) effect: PhysicalPublicationEffect,
}

/// A WAL frame command carries the sealed frame itself: its bytes and the
/// digest its encoder established over them travel as one value.
pub struct PhysicalWalSegmentCreateExecutorCommand {
    pub(in crate::physical_runtime) work: ResourceAdmittedPhysicalWork,
    pub(in crate::physical_runtime) artifact: worth_store_physical_backend::ArtifactTreeFile,
    pub(in crate::physical_runtime) range: worth_store_physical_backend::ArtifactNewWriteRange,
    pub(in crate::physical_runtime) frame: EncodedWalFrameV1,
}

pub struct PhysicalWalAppendExecutorCommand {
    pub(in crate::physical_runtime) work: ResourceAdmittedPhysicalWork,
    pub(in crate::physical_runtime) artifact: worth_store_physical_backend::ArtifactTreeFile,
    pub(in crate::physical_runtime) range: worth_store_physical_backend::ArtifactAppendRange,
    pub(in crate::physical_runtime) frame: EncodedWalFrameV1,
}

pub struct PhysicalWalBarrierExecutorCommand {
    pub(in crate::physical_runtime) work: ResourceAdmittedPhysicalWork,
    pub(in crate::physical_runtime) artifact: worth_store_physical_backend::ArtifactTreeFile,
    pub(in crate::physical_runtime) binding_digest: [u8; 32],
    pub(in crate::physical_runtime) strength: worth_store_physical_backend::SyncStrength,
}

pub struct PhysicalCheckpointExecutorCommand {
    pub(in crate::physical_runtime) work: ResourceAdmittedPhysicalWork,
    pub(in crate::physical_runtime) payload: Option<PhysicalCheckpointCommandPayload>,
    pub(in crate::physical_runtime) payload_digest: Option<[u8; 32]>,
}

pub struct PhysicalWalReclamationExecutorCommand {
    pub(in crate::physical_runtime) work: ResourceAdmittedPhysicalWork,
}

impl PhysicalExecutorCommand {
    pub const fn identity(&self) -> super::super::super::PhysicalWorkIdentity {
        self.intent().identity()
    }

    pub(in crate::physical_runtime) const fn intent(
        &self,
    ) -> &super::super::super::PhysicalWorkIntent {
        match self {
            Self::Inspection(command) => command.work.intent(),
            Self::Metadata(command) => command.work.intent(),
            Self::Read(command) => command.work.intent(),
            Self::ExactWrite(command) | Self::Publication(command) => command.work.intent(),
            Self::NewArtifact(command) => command.work.intent(),
            Self::PublicationEffect(command) => command.work.intent(),
            Self::RootPublicationEffect(command) => command.work.intent(),
            Self::ResidencyWriteback(command) => command.work.intent(),
            Self::WalSegmentCreate(command) => command.work.intent(),
            Self::WalAppend(command) => command.work.intent(),
            Self::WalBarrier(command) => command.work.intent(),
            Self::Checkpoint(command) => command.work.intent(),
            Self::WalReclamation(command) => command.work.intent(),
        }
    }

    pub(in crate::physical_runtime) fn is_cancelled(&self) -> bool {
        match self {
            Self::Inspection(command) => command.work.is_cancelled(),
            Self::Metadata(command) => command.work.is_cancelled(),
            Self::Read(command) => command.work.is_cancelled(),
            Self::ExactWrite(command) | Self::Publication(command) => command.work.is_cancelled(),
            Self::NewArtifact(command) => command.work.is_cancelled(),
            Self::PublicationEffect(command) => command.work.is_cancelled(),
            Self::RootPublicationEffect(command) => command.work.is_cancelled(),
            Self::ResidencyWriteback(command) => command.work.is_cancelled(),
            Self::WalSegmentCreate(command) => command.work.is_cancelled(),
            Self::WalAppend(command) => command.work.is_cancelled(),
            Self::WalBarrier(command) => command.work.is_cancelled(),
            Self::Checkpoint(command) => command.work.is_cancelled(),
            Self::WalReclamation(command) => command.work.is_cancelled(),
        }
    }

    pub(in crate::physical_runtime) const fn wal_barrier_completion_binding(
        &self,
    ) -> Option<(super::super::super::PhysicalWalBarrierScope, [u8; 32])> {
        match self {
            Self::WalBarrier(command) => Some((
                command
                    .work
                    .intent()
                    .scope()
                    .wal_barrier_target()
                    .expect("WAL barrier commands retain exact WAL barrier scope"),
                command.binding_digest,
            )),
            _ => None,
        }
    }

    pub(in crate::physical_runtime) fn residency_writeback(
        work: ResourceAdmittedPhysicalWork,
        claim: PhysicalWritebackClaim,
        declaration: worth_store_buffer_pool::BufferPoolWritebackQueueExecutionDeclaration,
    ) -> Self {
        Self::ResidencyWriteback(PhysicalResidencyWritebackExecutorCommand {
            work,
            claim,
            declaration,
        })
    }
}

pub(super) fn require_family(
    work: &ResourceAdmittedPhysicalWork,
    expected: PhysicalWorkOperationFamily,
) -> Result<(), PhysicalExecutorCommandDenial> {
    (work.intent().operation() == expected)
        .then_some(())
        .ok_or(PhysicalExecutorCommandDenial::OperationFamilyMismatch)
}
