//! The sole public aggregation surface for `worth-runtime-world`.
//!
//! This module contains exports only. Runtime behavior remains in the private
//! owner modules so callers cannot reach around the composition boundary.
pub use crate::durability::{
    PreparedWorldCheckpoint, PreparedWorldHomeData, PreparedWorldHomeSource,
    RefusedWorldRootReadmission, RuntimeWorldDurableMedium, WorldCheckpointBranchStatus,
    WorldCheckpointJournalRecord, WorldCheckpointOriginRetirement,
    WorldCheckpointOriginRetirementDenial, WorldCheckpointPort, WorldCheckpointReadSource,
    WorldCheckpointReadView, WorldCheckpointSelection, WorldCheckpointSubject,
    WorldDurableArtifact, WorldDurableFrameDenial, WorldDurableHomeBinding,
    WorldDurableMediumDenial, WorldHomeProgramLineage, WorldOccurrenceFollower,
    WorldOccurrenceFollowerFate, WorldOccurrenceFollowerScope, WorldOriginalObservation,
    WorldOriginalObservationDenial, WorldOriginalStateObservation, WorldProgramActivationHistory,
    WorldPublicationCompletion, WorldPublicationObservation, WorldPublicationTaskPosture,
    WorldReadmissionDenial, WorldRelationalCommitEvidence,
};
pub use crate::global_relational::blobs::{
    reachability_entry, AttemptBlobMedia, AttemptBlobStaging, AttemptStagingGuard, BlobAttachment, BlobCollection, BlobPromotion, BlobRef, BlobSnapshotHold,
    BlobStageDenial, BlobStageUpload, BlobStaging, BlobStagingDeletion, ResumableStageClaim,
    StagedBlob, StagedBlobId,
};

pub use worth_global_substrate::{
    BranchSelection, CrossBranchHeads, HeadMove, HeadMoveDenial, HeadMovePlan, ReachabilityChange,
};

pub use crate::head_move::{
    observed_branch, HeadMoveFollowerScope, RuntimeWorldHeadMoveProvider, WorldHeadMove,
    WorldHeadMoveFate, WorldHeadMoveFollower, WorldHeadMoveKind, WorldHeadMovePlan,
    WorldHeadMoveRefusal,
};

// Public signatures below name the already-issued component owner bundles and
// tokens. Re-exporting those exact types here keeps the World facade complete
// without exposing a constructor or a second authority path.
pub use worth_relational::facade::branch::{
    AdmittedRelationalBranchBasis, RelationalBranchBasisAdmissionIdentity,
    RelationalBranchBasisPort, RelationalBranchIdentity, RelationalOwnerServicePorts,
};

pub use worth_relational::facade::history::{RelationalCommitIdentity, RelationalCommitReceipt};

pub use worth_relational::facade::mvcc::RelationalTransactionIntent;

pub use worth_runtime_bridge::facade::{
    AdmittedRuntimeWorldCorrespondenceBasis, RuntimeWorldCorrespondencePort,
};

pub use worth_signal::facade::branch::{
    AdmittedSignalBranchBasis, SignalBranchAdvanceOutcome, SignalBranchBasisAdmissionIdentity,
    SignalBranchForkOutcome, SignalOwnerCancellationToken, SignalOwnerServicePorts,
};

pub use worth_signal::facade::{SignalError, SignalTransaction};

pub use crate::basis::AdmittedCompositeRuntimeWorldBasis;

pub use crate::branch::{
    BranchProtection, BranchProtectionDenial, BranchProtectionState, CurrentProductHead,
    FrontierTag, HomeFrontierId, ProductBranchMergeDenial, RuntimeWorldReferenceDenial,
    SettlementMovementKind, TagName, WorkspaceCustodyMode, TAG_REFERENCE_PREFIX,
};

pub use crate::branch::{
    InstalledProductBranchMetadata, InstalledProductBranches, NoEffectRuntimeWorldBootstrap,
    ObservedProductBranches, OwnerRetirementWork, PerformedRuntimeWorldBootstrap,
    PreparedProductExactHistoryPage, ProductBranchAncestorSelection,
    ProductBranchAncestorSelectionDenial, ProductBranchCreationIntent, ProductBranchCreationPlans,
    ProductBranchCurrentnessDenial, ProductBranchCurrentnessFailure, ProductBranchHistoryTraversal,
    ProductBranchInventoryDenial, ProductBranchName, ProductBranchNameDenial,
    ProductBranchObservation, ProductBranchObservationMismatch,
    ProductBranchObservationMismatchAxis, ProductBranchPurpose, ProductBranchReferenceDescription,
    ProductBranchReferenceReadmissionDenial, ProductBranchReferenceSnapshot,
    ProductBranchRetirementReport, ProductExactHistoryCursor, ProductExactHistoryDenial,
    ProductExactHistoryPage, RecoveredRuntimeWorldRootAuthority, RelationalBranchCreationPlan,
    RetainedProductBranchCreationSource, RuntimeWorldBootstrapIntent,
    RuntimeWorldBootstrapNoEffectCause, RuntimeWorldBootstrapOutcome,
    RuntimeWorldBranchAdmissionDenial, RuntimeWorldBranchArchiveDenial,
    RuntimeWorldBranchRetirementDenial, RuntimeWorldRetainedBranchAdmissionDenial,
    SignalBranchCreationPlan, WorldDurableBootstrapOutcome, WorldDurableBootstrapRefusal,
    WorldOwnedSignalRetirement,
};

pub use crate::budget::{
    RuntimeWorldBranchBudgetInstallation, RuntimeWorldBudgetDenial, RuntimeWorldBudgetInstallation,
    RuntimeWorldBudgetLimit, RuntimeWorldBudgetResource, RuntimeWorldBudgets,
    RuntimeWorldCustodyBudgetInstallation, RuntimeWorldHistoryBudgetInstallation,
    RuntimeWorldObservationBudgetInstallation, RuntimeWorldPublicationBudgetInstallation,
    RuntimeWorldRecoveryBudgetInstallation, RuntimeWorldRetentionBudgetInstallation,
};

pub use crate::history::{
    CompositeMergeBaseDenial, DirectedPatchDenial, DirectedPatchId, EventId, FastForwardRelation,
    MergeParents, PatchDirection, PatchStanding, PatchStandingReport, RetainedCommitProvenance,
    RetainedCommitRange, RetainedDirectedPatch, RetainedFastForward, RetainedMergeBases,
    RetainedProvenanceKind, RetainedRangeCommit,
};

pub use crate::history::{
    CompositeAncestorSelectionDenial, CompositeCallerCorrelation, CompositeCommitParent,
    CompositeCommitProvenance, CompositeComponentChangePosture, CompositeHistoryCatalogDenial,
    CompositeHistoryTraversal, CompositeRuntimeWorldCommit, CompositeSignalPublicationIdentity,
    HistoryReclamationDenial, RuntimeWorldFundedPublicationPage,
    RuntimeWorldPerformedPublicationProtection, RuntimeWorldPublicationCursor,
    RuntimeWorldPublicationFrontier, RuntimeWorldPublicationPage, RuntimeWorldPublicationRow,
    WorldObservedHomePublication, WorldObservedMemoryPublication, WorldReadmittedPublication,
    WorldReadmittedPublicationDenial,
};

pub use crate::identity::{
    CompositeBasisKey, CompositeCommitIdentity, CompositePublicationAttemptIdentity,
    ProductBranchIdentity, ProductBranchIncarnation, ProductBranchReferenceGeneration,
    ProductUnpublishedOwnerEffectsIdentity, RuntimeWorldIdentityExhaustion,
    RuntimeWorldOwnerIdentity,
};
pub use crate::publication::{
    home_transition_caller_association_commitment, ReservedWorldHomeTransitionAssignments,
    WorldDurablePublicationDenial, WorldDurablePublicationOutcome, WorldHomeTransitionEffectDenial,
    WorldHomeTransitionEffectInterruption, WorldHomeTransitionEffectOutcome,
    WorldHomeTransitionEffectProgress, WorldHomeTransitionOpenResumeDenial,
    WorldHomeTransitionOpenResumeRefused, WorldHomeTransitionReservationRefusal,
    WorldHomeTransitionStepReservation, WorldHomeTransitionUnopenedDenial,
    WorldNativePreparationDenial, WorldNativePreparationRefusal, WorldOpenAttemptOutcome,
    WorldOpenAttemptRefusal, WorldOpenedPublicationAttempt, WorldPendingDurablePublication,
    WorldPendingOpenAttempt, WorldPreparedPublicationWithSignal,
    WorldPreparedPublicationWithoutSignal, WorldQueryNativePreparation,
    WorldQuerySignalPreparation,
};

pub use crate::lifecycle::{
    MissingRuntimeWorldInput, RuntimeWorldBranchCreationCompletion,
    RuntimeWorldBranchCreationNoEffect, RuntimeWorldBranchCreationOutcome,
    RuntimeWorldBranchCreationRelease, RuntimeWorldBranchPort, RuntimeWorldBuildDenial,
    RuntimeWorldClock, RuntimeWorldCloseDenial, RuntimeWorldCloseReport,
    RuntimeWorldExecutionPlacement, RuntimeWorldHistoryCustodyPort,
    RuntimeWorldHomeBranchCreationRequest, RuntimeWorldInspectionPort, RuntimeWorldInstant,
    RuntimeWorldLifecyclePort, RuntimeWorldObservationPort,
    RuntimeWorldOwnedAsyncManagedRevalidationDenial, RuntimeWorldOwnedAsyncRequestAdmissionDenial,
    RuntimeWorldOwner, RuntimeWorldOwnerBuilder, RuntimeWorldOwnerLifecycleObservation,
    RuntimeWorldOwnerUnavailable, RuntimeWorldPublicationPort, RuntimeWorldRecoveredCustodyReport,
    RuntimeWorldRecoveryPort, RuntimeWorldResultSnapshotCleanup,
    RuntimeWorldResultSnapshotCleanupDenial, RuntimeWorldResultSnapshotCleanupProgress,
    RuntimeWorldRetainedRecordReport, RuntimeWorldServiceDenial, RuntimeWorldUnboundHomeBuilder,
    WorldHomeProgramBindingDenial, WorldSignalForkPreparationDenial, WorldSignalLegDenial,
    WorldSignalRetirementDenial,
};

pub use crate::publication::{
    CompositeAttemptProgress, CompositeComponentIntent, CompositeOwnerExecutionResults,
    CompositePublicationCostCounters, CompositePublicationIntent, CompositeRelationalOwnerResult,
    ConsumedCompositePublication, CurrentProductReadDependencyDenial, NoEffectCause,
    NoEffectCompositePublication, PerformedCompositePublication, PlannedProductReferenceSuccessor,
    PreparedCompositePublicationWithSignal, PreparedCompositePublicationWithoutSignal,
    PreparedConditionalDefinitionRecovery, RuntimeWorldCancellationSource,
    RuntimeWorldCancellationToken, RuntimeWorldConditionalDefinitionPublicationOutcome,
    RuntimeWorldPublicationOutcome, RuntimeWorldPublicationPhase,
    RuntimeWorldUnpublishedConditionalDefinition, SignalAttemptProgress,
    SignalComponentPlanPosture, WithSignal, WithoutSignal,
};

pub use crate::recovery::{
    PerformedPublicationRecoveryDenial, ProductUnpublishedCause, ProductUnpublishedCleanup,
    ProductUnpublishedNextAction, ProductUnpublishedOwnerEffects, ProductUnpublishedRecoveryHandle,
    RecoveryContinuationContract, RuntimeWorldRecoveryDenial, RuntimeWorldRecoveryRequestDenial,
    RuntimeWorldSettledRelationalAdoptionDenial, WorldRecoveredContinuationDenial,
    WorldRecoveredContinuationOutcome, WorldRecoveredReleaseOutcome,
    WorldRecoveredUnpublishedEffects, WorldReleasedEffects, WorldReleasedOriginal,
};

pub use crate::inspection::{
    RuntimeWorldHistorySnapshot, RuntimeWorldRecoveredOriginal, RuntimeWorldRecoveryCosts,
    RuntimeWorldRecoveryCursor, RuntimeWorldRecoveryPage, RuntimeWorldRecoveryRecordState,
    RuntimeWorldRecoveryRow, RuntimeWorldRecoverySnapshot, RuntimeWorldRetentionEntry,
    RuntimeWorldRetentionInspectionDenial, RuntimeWorldRetentionKey, RuntimeWorldRetentionSnapshot,
};

pub use crate::retention::frontier_index::{
    AsOfTimeDenial, FrontierAtTimeDenial, FrontierOutOfSequence, HomeFrontierIndex,
    PublishedFrontier, PublishedFrontierRoot,
};
pub use crate::retention::frontier_pin::{
    FrontierPinCustody, FrontierPinPage, HomeFrontierComponents, HomeRootManifest, LeaseState,
    LeaseTransition, NestedDropPolicy, PhysicalRootPointer, PinId, PinScope, PinSpec,
    PinnedFrontierLease, RetentionPortDenial, RuntimeWorldFrontierRetention,
    RuntimeWorldRetentionPort,
};
pub use crate::retention::historical_cursor::{
    AdmittedHistoricalProjection, BranchOriginIdentity, CanonicalCursorKey, CanonicalKeyDomain,
    HistoricalBasisRetentionKind, HistoricalBasisRow, HistoricalQueryContract,
    HistoricalReadDenial, HistoricalResidencyPoolSnapshot, RetainedBasisTokenDecodeError,
    RetainedBasisTokenFields, SchemaVersionIdentity, MAX_BRANCH_ID_BYTES,
    MAX_CANONICAL_CURSOR_KEY_BYTES, MAX_SCHEMA_ID_BYTES, ORDERING_CANONICAL_ASC,
    PROJECTION_CANONICAL_FULL, PROJECTION_CANONICAL_HEAD_ONLY, PROJECTION_CANONICAL_KEYS_ONLY,
    PROJECTION_QUERY_ROWS, RETAINED_BASIS_TOKEN_PREFIX, RETAINED_BASIS_TOKEN_VERSION,
};

pub use worth_relational::facade::transactions::CommitResult;

pub use crate::lifecycle::{
    RuntimeWorldOperationControlForTest, RuntimeWorldProductCurrentnessPauseForTest,
};

pub use crate::lifecycle::{
    world_branch_reads_on_this_thread_for_test, RuntimeWorldReadObservation,
};

pub use crate::publication::{
    ConsumedPublicationRetirement, ConsumedPublicationRetirementDenial,
    ConsumedPublicationRetirementProgress, PreparedConsumedPublicationRetirement,
    RetiredConsumedPublication,
};

pub use crate::lifecycle::{
    RetiredRuntimeWorldHome, RuntimeWorldHomeRetirement, RuntimeWorldHomeRetirementDenial,
    RuntimeWorldHomeRetirementProgress,
};

pub use crate::lifecycle::{
    RuntimeWorldAuthoredSignalAttachment, RuntimeWorldAuthoredSignalAttachmentDenial,
};

pub use crate::lifecycle::RuntimeWorldAuthoredHomeBuilder;

pub use crate::publication::world_branch_program_source_commitment;

pub use crate::lifecycle::{
    ProductBranchNavigationDenial, ProductNavigationPrincipal, ProductRootAdoptionDenial,
    RecoveredNavigationAudit,
};

pub use crate::global_relational::{
    ExpectedSubstrateRev, GlobalAuthorizationObservationDenial, GlobalAuthorizationSubject,
    GlobalRelationalCommit, GlobalRelationalDenial, GlobalRelationalRead,
    GlobalRelationalRecoveryDenial, GlobalRelationalWorld, GlobalRelationalWrite, SubstrateDenial,
    SubstrateReadLoan, SubstrateSeq, SubstrateWritePosture,
};
pub use crate::retention::{RetentionObligationDenial, RetentionTransferDenial};

pub use crate::historical_window_proof::compute_resume_anchor_proof;
