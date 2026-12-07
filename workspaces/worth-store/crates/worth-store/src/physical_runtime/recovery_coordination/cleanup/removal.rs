use worth_store_physical_backend::PhysicalRecoveryMediaGeneration;
use worth_store_physical_format::wal::{
    LogSequenceNumber, WalLsnRange, WalSegmentArtifactIdentity,
};
use worth_store_physical_format::{
    store_namespace::StableStoreIdentity, PhysicalCheckpointIdentity,
    PhysicalRecordFormatDeclaration,
};

use crate::physical_runtime::PhysicalWorkCompletionPosture;

use super::super::{PerformedRecoveryPhysicalEffect, RecoveryCleanupRemovalAction};

mod binding;
mod execution;
mod request;
pub(super) use execution::execute;

pub(in crate::physical_runtime) struct PhysicalRecoveryCleanupRemovalCommand {
    store: StableStoreIdentity,
    media_generation: PhysicalRecoveryMediaGeneration,
    session: [u8; 16],
    plan: [u8; 32],
    published_generation: u64,
    format: PhysicalRecordFormatDeclaration,
    checkpoint: PhysicalCheckpointIdentity,
    compaction_generation: u64,
    compaction_digest: [u8; 32],
    retained_boundary: LogSequenceNumber,
    artifact: WalSegmentArtifactIdentity,
    lsn_range: WalLsnRange,
    byte_count: u64,
    selector_read: worth_store_physical_backend::CompletedScheduledRecoveryReopenRead,
    root_read: worth_store_physical_backend::CompletedScheduledRecoveryReopenRead,
    checkpoint_stream: crate::physical_runtime::SharedRecoveryCheckpoint,
    admitted_wal: crate::physical_runtime::IntegrityAdmittedRecoveryWalSegment,
}

pub struct CompletedPhysicalRecoveryCleanupRemoval {
    performed: PerformedRecoveryPhysicalEffect<RecoveryCleanupRemovalAction>,
    revalidation: crate::physical_runtime::RecoveryCleanupArtifactRevalidationProgress,
}

pub struct PhysicalRecoveryCleanupRemovalDenial {
    kind: PhysicalRecoveryCleanupRemovalDenialKind,
    physical: Option<crate::physical_runtime::DeniedRecoveryCleanupPhysicalRemoval>,
    work: Option<crate::physical_runtime::PhysicalWorkIdentity>,
    completion: Option<PhysicalWorkCompletionPosture>,
    integrity: Option<crate::physical_runtime::RootProtocolAdmissionDenial>,
}

pub enum PhysicalRecoveryCleanupRemovalDenialKind {
    InvalidCommand,
    Admission(super::admission::PhysicalRecoveryCleanupAdmissionDenial),
    Execution(crate::physical_runtime::PhysicalWorkPreEffectDenial),
    Media(crate::physical_runtime::RecoveryCleanupRemovalDenialCause),
}

pub enum PhysicalRecoveryCleanupRemovalIndeterminate {
    Media {
        physical: crate::physical_runtime::IndeterminateRecoveryCleanupPhysicalRemoval,
        completion: PhysicalWorkCompletionPosture,
    },
    Dispatch {
        physical: crate::physical_runtime::CompletedRecoveryCleanupPhysicalRemoval,
        revalidation: crate::physical_runtime::RecoveryCleanupArtifactRevalidationProgress,
        posture: PhysicalWorkCompletionPosture,
    },
    Yieldpoint {
        physical: crate::physical_runtime::CompletedRecoveryCleanupPhysicalRemoval,
        revalidation: crate::physical_runtime::RecoveryCleanupArtifactRevalidationProgress,
        wait: crate::physical_runtime::PhysicalRecoveryYieldpointWaitResult,
    },
}

pub enum PhysicalRecoveryCleanupRemovalOutcome {
    Completed(CompletedPhysicalRecoveryCleanupRemoval),
    DeniedBeforeEffect(PhysicalRecoveryCleanupRemovalDenial),
    Indeterminate(PhysicalRecoveryCleanupRemovalIndeterminate),
}

impl PhysicalRecoveryCleanupRemovalCommand {
    pub(in crate::physical_runtime) fn from_freshness(
        basis: crate::physical_runtime::recovery_freshness::StoreRecoveryCleanupRemovalBasis,
        selector_read: worth_store_physical_backend::CompletedScheduledRecoveryReopenRead,
        checkpoint_stream: crate::physical_runtime::SharedRecoveryCheckpoint,
        admitted_wal: crate::physical_runtime::IntegrityAdmittedRecoveryWalSegment,
    ) -> Self {
        let root_read = basis.root_read();
        Self {
            store: basis.store(),
            media_generation: basis.media_generation(),
            session: basis.session(),
            plan: basis.plan(),
            published_generation: basis.published_generation(),
            format: basis.format(),
            checkpoint: basis.checkpoint(),
            compaction_generation: basis.compaction_generation(),
            compaction_digest: basis.compaction_digest(),
            retained_boundary: basis.retained_boundary(),
            artifact: basis.artifact(),
            lsn_range: basis.lsn_range(),
            byte_count: basis.byte_count(),
            selector_read,
            root_read,
            checkpoint_stream,
            admitted_wal,
        }
    }
}

impl CompletedPhysicalRecoveryCleanupRemoval {
    pub const fn performed(
        &self,
    ) -> &PerformedRecoveryPhysicalEffect<RecoveryCleanupRemovalAction> {
        &self.performed
    }
    pub fn into_performed(self) -> PerformedRecoveryPhysicalEffect<RecoveryCleanupRemovalAction> {
        self.performed
    }
    pub const fn revalidation(
        &self,
    ) -> crate::physical_runtime::RecoveryCleanupArtifactRevalidationProgress {
        self.revalidation
    }
}

impl PhysicalRecoveryCleanupRemovalDenial {
    pub const fn kind(&self) -> &PhysicalRecoveryCleanupRemovalDenialKind {
        &self.kind
    }
    pub const fn physical(
        &self,
    ) -> Option<&crate::physical_runtime::DeniedRecoveryCleanupPhysicalRemoval> {
        self.physical.as_ref()
    }
    pub const fn work(&self) -> Option<crate::physical_runtime::PhysicalWorkIdentity> {
        self.work
    }
    pub const fn completion(&self) -> Option<PhysicalWorkCompletionPosture> {
        self.completion
    }
    pub const fn integrity(&self) -> Option<crate::physical_runtime::RootProtocolAdmissionDenial> {
        self.integrity
    }
}

impl PhysicalRecoveryCleanupRemovalIndeterminate {
    pub const fn revalidation(
        &self,
    ) -> crate::physical_runtime::RecoveryCleanupArtifactRevalidationProgress {
        match self {
            Self::Media { physical, .. } => physical.revalidation(),
            Self::Dispatch { revalidation, .. } | Self::Yieldpoint { revalidation, .. } => {
                *revalidation
            }
        }
    }
}
