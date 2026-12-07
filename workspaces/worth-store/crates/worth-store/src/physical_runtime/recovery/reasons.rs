//! Typed evidence retained by physical open refusals.

use worth_store_physical_backend::{ArtifactTreeFailure, BackendCapabilityAdmissionDenial};
use worth_store_physical_format::{PhysicalRecordFormatDeclaration, PhysicalRecordFormatDenial};

use crate::physical_runtime::{
    record_serving::{
        ArenaAllocationDenial, PhysicalRecordResidencyFailure, RecordAppendError,
        SettledRootProjectionMergeDenial,
    },
    PhysicalBindingCompactionReopenFailure, PhysicalIdempotencyReopenFailure,
    PhysicalReadProtectionDenial, PhysicalRecordFormatMismatch, PhysicalWalOpenFailure,
    PhysicalWorkOperationFamily, PhysicalWorkProfileDenial, PhysicalWorkRecoveryTarget,
    RecordServingStaleReason, ReleaseCertificateCapacityDenial,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecoverySelectorReason {
    IncompleteRecordFamily,
    CatalogMissing,
    CatalogDamaged,
    NoPublishedSelector,
    NoIntactSelectedRoot,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecoveryCheckpointReason {
    AmbiguousRecordFamily,
    RootDamaged,
    Residency(PhysicalRecordResidencyFailure),
    FreeSpaceManifestDamaged,
    Stale(RecordServingStaleReason),
    Checkpoint(Box<PhysicalBindingCompactionReopenFailure>),
    Idempotency(Box<PhysicalIdempotencyReopenFailure>),
    CheckpointCustodyMismatch,
    CheckpointCustodyRequired,
    RecoveredHeadWitnessMismatch,
    RecoveredWalReadRejected,
    RecoveredCheckpointReadRejected,
    RecoveredHeadReadRejected,
    RecoveredCustodyResidentRejected,
    MissingPublishedGeneration,
    Work(RecoveryWorkReason),
    BlobCatalog(RecoveryBlobCatalogReason),
    ReleaseCustody(Box<ReleaseCertificateCapacityDenial>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecoveryWorkReason {
    DamagedJournal,
    UnresolvedObligation {
        family: PhysicalWorkOperationFamily,
        target: PhysicalWorkRecoveryTarget,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecoveryBlobCatalogReason {
    DirectoryRejected,
    RootRejected,
    ScanRejected,
    PublicationRejected,
    InvalidKey(crate::physical_runtime::PhysicalIndexPointKeyDenial),
    PublicationDamaged(worth_store_physical_format::BlobRecordDenial),
    LeafBindingMismatch,
    LatestPublicationMissing,
    SourceRecordsMissing,
    RebuildRejected,
    RebuildStillStale,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecoveryWalReason {
    Inventory(PhysicalWalOpenFailure),
    Replay(RecoveryReplayReason),
    Append {
        stage: RecoveryReplayReason,
        failure: Box<RecordAppendError>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecoveryReplayReason {
    ManifestCapacity,
    RootMismatch,
    ManifestCapacityTransition,
    EmptyRootAllocation,
    EmptyGroup,
    GroupProjection(SettledRootProjectionMergeDenial),
    ArenaReservation,
    ExtentReservation(ArenaAllocationDenial),
    PublicationIdentity,
    BeginRoot,
    BuildSuccessor,
    SelectionTail,
    RootFrameSet,
    ManifestFrames,
    InstallSuccessor,
    CopySourceRequired,
    RewriteBinding,
    RewriteSource,
    InvalidDataTarget,
    InvalidDataDeclaration,
    InvalidFrameSet,
    FrameBudgetOverflow,
    StageDataFrame,
    IncompleteData,
    BlobGeneration,
    AnchorRoster,
    ReleaseCustodyRequired,
    SettlementBindingMismatch,
    SettlementAlreadyTerminal,
    SettlementBeforeWalBinding,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecoveryMediaReason {
    Artifact(ArtifactTreeFailure),
    IdentityEntropyUnavailable,
    FormatEncoding,
    WalRead,
    RuntimeReleased,
    Publication(RecoveryPublicationReason),
    Retirement(crate::physical_runtime::PhysicalRetirementDenial),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecoveryPublicationReason {
    EarlierCollapseStopped,
    WalFlush,
    FrameWriteback,
    ArtifactSynchronization,
    CatalogReplacement,
    NamespaceSynchronization,
    SuccessorLineage,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecoveryPolicyDenial {
    ConfigurationMismatch,
    ResidencyPolicyFormatMismatch {
        configured: PhysicalRecordFormatDeclaration,
        admitted: PhysicalRecordFormatDeclaration,
    },
    RecordFormatMismatch(PhysicalRecordFormatMismatch),
    RecordFormatRejected(PhysicalRecordFormatDenial),
    DurabilityAdmissionBasisMismatch,
    RecoveredResidencyPolicyMismatch,
    WorkProfile(PhysicalWorkProfileDenial),
    BackendCapability(BackendCapabilityAdmissionDenial),
    ReadProtection(PhysicalReadProtectionDenial),
    Residency(PhysicalRecordResidencyFailure),
    WalAllocationRejected,
    CheckpointAllocationRejected,
    PublicationRetentionRejected,
    ReleaseCustodyCapacity,
    BlobCatalogCapacity,
    ReplayPlacementRejected,
    ReplayArena(ArenaAllocationDenial),
    ReplayAppend(Box<RecordAppendError>),
}
