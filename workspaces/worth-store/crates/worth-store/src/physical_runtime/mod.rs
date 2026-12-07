mod admission;
mod anchored_records;
mod artifact_family;
mod availability;
#[cfg(any(test, feature = "certification-test-authority"))]
pub(crate) mod barrier_trace;
mod blob;
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "S4-A2 connects the standalone cache to serving")
)]
pub(in crate::physical_runtime) mod cache;
#[cfg(feature = "certification-test-authority")]
mod certification_input;
mod diagnostics;
mod durability;
pub mod executor;
mod identity;
mod instance;
mod integrity;
mod layout;
mod lifecycle;
#[cfg(feature = "certification-test-authority")]
mod media_evidence;
mod media_ownership;
mod observation;
mod ordered_journal;
mod record_serving;
mod recovery;
#[cfg(feature = "recovery-runtime-owner")]
mod recovery_construction;
#[cfg(feature = "recovery-runtime-owner")]
mod recovery_coordination;
#[cfg(feature = "recovery-runtime-owner")]
mod recovery_freshness;
mod recovery_residency;
pub mod recovery_wal;
#[cfg(feature = "recovery-runtime-owner")]
mod recovery_yieldpoint;
mod resource_lifecycle;
mod root_admission;
mod runtime;
#[path = "shutdown/mod.rs"]
pub(in crate::physical_runtime) mod shutdown;
#[path = "shutdown.rs"]
mod shutdown_coordinator;
pub mod stability;
#[cfg(test)]
mod terminal_head_retirement_fixture;
mod work;
pub use admission::{
    AdmissionError, BudgetEnvelopeDenial, CancelledPhysicalRuntimeAdmission,
    DeclaredStoreRootDenialKind, PhysicalRuntimeAdmission, PhysicalStore, StorageBudgetConfig,
    StorageBudgetEnvelope, StorageBudgetMismatch, MIN_STORAGE_CHUNK_BYTES,
};
pub use anchored_records::*;
pub use availability::{CapabilityAvailability, InstalledCapabilityStatus, PhysicalCapability};
pub use blob::{
    AdmittedBlobScope, BlobAppendFailure, BlobCheckpointLimit, BlobChunkSize, BlobChunkSizeDenial,
    BlobDeclarationDenial, BlobDedupeFailure, BlobFacadeDenial, BlobGeneration,
    BlobIngestClaimDenial, BlobIngestDeclaration, BlobIngestFailure, BlobIngestFrontier,
    BlobIngestSession, BlobMemoryDenial, BlobMemoryObservation, BlobMovementFailure,
    BlobMovementReadHold, BlobMovementReceipt, BlobMovementSession, BlobObjectId,
    BlobReachabilityFailure, BlobReachabilityLimits, BlobReachabilityObservation,
    BlobReachabilityRecord, BlobReadFailure, BlobReadLimits, BlobReadObservation,
    BlobReadOpenFailure, BlobReadSession, BlobReclaimContinuationFailure, BlobReclaimDeferral,
    BlobReclaimDisplacedExtent, BlobReclaimDisposition, BlobReclaimFailure, BlobReclaimHandle,
    BlobReclaimLimitDenial, BlobReclaimLimits, BlobReclaimObservation, BlobReclaimPublicationStage,
    BlobReclaimReceipt, BlobReclaimRequest, BlobReclaimRetirement, BlobReclaimRetirementBudget,
    BlobRecordReachability, BlobResidentComponent, BlobResumeFailure, BlobResumeLimits,
    BlobResumeObservation, BlobResumeToken, BlobResumeTokenDenial, BlobScrubTargetFailure,
    BlobSessionId, BlobTerminalDisposition, BlobTerminalFailure, BlobTerminalHeadRetirementDenial,
    BlobTerminalHeadRetirementFailure, BlobTerminalHeadRetirementReceipt,
    BlobTerminalHeadRetirementRequest, BlobTerminalLimits, BlobTerminalReceipt, PhysicalBlobFacade,
    PublishedBlobGeneration,
};
pub use cache::FrameCacheStats;
pub use diagnostics::{ProcessRuntimeCounterSnapshot, RuntimeCounterSnapshot};
pub use durability::{
    lower_physical_durability_performance_receipt, plan_extent_copy, truncate_wal_below,
    AchievedDurability, AdmittedPhysicalDurabilityGroup, AdmittedPhysicalDurabilityGroupMember,
    AdmittedPhysicalDurabilityPolicy, CanonicalRedoRecords, CertifiedPriorPageBasis,
    CertifiedPriorPageImage, CheckpointMemoryLimit, CheckpointPerformanceExpectation,
    CloseoutPerformanceExpectation, CommittedRoot, CompletedPhysicalCheckpoint,
    CompletedPhysicalMutation, CompletedPhysicalRootPublication,
    CompletedUnobservedPhysicalMutation, ConfiguredPhysicalDurabilityDeclaration,
    ContiguousRetainedWalTail, DataDispatchedPhysicalMutation, DataSettledPhysicalMutation,
    DataSettledPhysicalMutationMembers, ExtentCopySourceRoot, GroupCommitDelay, GroupCommitLimit,
    GroupCommitPerformanceExpectation, IdempotencyPerformanceExpectation,
    IdempotencyRetentionGenerations, IndeterminatePhysicalCheckpoint,
    IndeterminatePhysicalCurrentRootAdvance, IndeterminatePhysicalDataDispatch,
    IndeterminatePhysicalMutation, IndeterminatePhysicalRootNamespaceDurability,
    IndeterminatePhysicalRootPublicationPreparation, IndeterminatePhysicalRootReplacement,
    IndeterminatePhysicalWalGroupAppend, IndeterminatePhysicalWalGroupBarrier,
    LiveIdempotencyBindingLimit, MaterializedRoot, PageBasisPerformanceExpectation, PageWalBasis,
    PendingUnresolvedMutationLimit, PhysicalArtifactResidueClassification,
    PhysicalBindingCompactionReopenFailure, PhysicalCheckpointCancellationOutcome,
    PhysicalCheckpointCaptureBasis, PhysicalCheckpointCaptureFailureKind,
    PhysicalCheckpointDeadline, PhysicalCheckpointDisposal, PhysicalCheckpointHandle,
    PhysicalCheckpointIdempotencyKey, PhysicalCheckpointOutcome, PhysicalCheckpointPolicy,
    PhysicalCheckpointPoll, PhysicalCheckpointProgress, PhysicalCheckpointProgressPhase,
    PhysicalCheckpointProvenNoEffectCause, PhysicalCheckpointRequest, PhysicalCheckpointShutdown,
    PhysicalCheckpointStartDeferred, PhysicalCheckpointStartDenial, PhysicalCheckpointStartFailure,
    PhysicalCheckpointStartOutcome, PhysicalCheckpointStartRebindRequired,
    PhysicalCheckpointStartStale, PhysicalCheckpointSubmission,
    PhysicalCurrentRootAdvanceFailureCause, PhysicalCurrentRootAdvanceOutcome,
    PhysicalDataDispatchFailureCause, PhysicalDataDispatchOutcome, PhysicalDataEffectSettlement,
    PhysicalDataEffectSource, PhysicalDataFrameIdentity, PhysicalDataFrameKind,
    PhysicalDataFrameSubject, PhysicalDataSettledGroupAdmissionOutcome,
    PhysicalDataSettledGroupDenial, PhysicalDataSettlementFailureCause,
    PhysicalDataSettlementOutcome, PhysicalDeadlineSpan, PhysicalDurabilityCloseoutDenial,
    PhysicalDurabilityCloseoutOutcome, PhysicalDurabilityDeclaration,
    PhysicalDurabilityDeclarationBuilder, PhysicalDurabilityGroupAdmissionDenial,
    PhysicalDurabilityGroupAdmissionOutcome, PhysicalDurabilityGroupBasis,
    PhysicalDurabilityGroupIdentity, PhysicalDurabilityGroupMemberBinding,
    PhysicalDurabilityGroupSealingDenial, PhysicalDurabilityObservation,
    PhysicalDurabilityPerformanceClaim, PhysicalDurabilityPerformanceContract,
    PhysicalDurabilityPerformanceEvidenceDenial, PhysicalDurabilityPerformanceSummary,
    PhysicalDurabilityPolicyAdmissionOutcome, PhysicalDurabilityPolicyDeferred,
    PhysicalDurabilityPolicyDenial, PhysicalDurabilityPolicyFailure,
    PhysicalDurabilityPolicyIdentity, PhysicalDurabilityPolicyRebindRequired,
    PhysicalDurabilityPolicyStale, PhysicalDurabilityRecoveryHandoff,
    PhysicalDurabilityReopenObservation, PhysicalExtentCopySettlementObservation,
    PhysicalGroupMemberOrdinal, PhysicalGroupQueueAdmissionTick, PhysicalIdempotencyPolicy,
    PhysicalIdempotencyReopenFailure, PhysicalIoPerformanceExpectation,
    PhysicalMutationAcknowledgment, PhysicalMutationBindingCompaction,
    PhysicalMutationCancellationOutcome, PhysicalMutationCompletedBreadth,
    PhysicalMutationDeadline, PhysicalMutationHandle, PhysicalMutationIdempotencyIssuanceDenial,
    PhysicalMutationIdempotencyKey, PhysicalMutationIdempotencyKeyIdentity,
    PhysicalMutationIdempotencyLease, PhysicalMutationIdempotencyMaterial,
    PhysicalMutationIdentity, PhysicalMutationIndeterminateStage, PhysicalMutationObservation,
    PhysicalMutationOutcome, PhysicalMutationPerformanceEvidence, PhysicalMutationPoll,
    PhysicalMutationPreSealAdmissionDetail, PhysicalMutationProgress,
    PhysicalMutationProgressPhase, PhysicalMutationProvenNoEffectCause, PhysicalMutationRequest,
    PhysicalMutationRequestFingerprint, PhysicalMutationRootPreparationFailure,
    PhysicalMutationShutdown, PhysicalMutationTerminalObservation,
    PhysicalNamespaceDurableCheckpointGeneration, PhysicalQueuePerformanceExpectation,
    PhysicalReclaimBudget, PhysicalReclaimPass, PhysicalReclaimPassEnd,
    PhysicalRecoveryAllocationAdmission, PhysicalRecoveryAttemptBindingFact,
    PhysicalRecoveryCheckpointBasis, PhysicalRecoveryCompletedMutationFact,
    PhysicalRecoveryOperationFact, PhysicalRecoveryOperationFate,
    PhysicalRecoveryOperationFateCounts, PhysicalRecoveryOperationFates, PhysicalRecoveryRootBasis,
    PhysicalRecoveryWalAttemptBinding, PhysicalRecoveryWalSegment, PhysicalRecoveryWalTail,
    PhysicalRedoLsn, PhysicalRedoTargetClaim, PhysicalRetirementDenial,
    PhysicalRootCandidateSynchronizationFailureCause, PhysicalRootCandidateWriteFailureCause,
    PhysicalRootCandidateWriteFailurePosture, PhysicalRootNamespaceDurabilityFailureCause,
    PhysicalRootNamespaceDurabilityNotStarted, PhysicalRootNamespaceDurabilityOutcome,
    PhysicalRootPreparationEffectPosture, PhysicalRootPublicationMemberIdentity,
    PhysicalRootPublicationPreparationFailureCause, PhysicalRootPublicationPreparationNotStarted,
    PhysicalRootPublicationPreparationOutcome, PhysicalRootPublicationTransitionDenial,
    PhysicalRootPublicationWorkFailureCause, PhysicalRootReplacementFailureCause,
    PhysicalRootReplacementNotStarted, PhysicalRootReplacementOutcome,
    PhysicalTrafficPerformanceExpectation, PhysicalWalAppendDeclaration,
    PhysicalWalAppendFailureCause, PhysicalWalAppendSettlement, PhysicalWalBarrierSettlement,
    PhysicalWalFrameWriteDisposition, PhysicalWalGroupAppendContinuation,
    PhysicalWalGroupAppendFailureCause, PhysicalWalGroupAppendOutcome,
    PhysicalWalGroupBarrierDeclaration, PhysicalWalGroupBarrierDeclarationDenial,
    PhysicalWalGroupBarrierFailureCause, PhysicalWalGroupBarrierOutcome,
    PhysicalWalGroupBarrierSettlement, PhysicalWalMemberBasis, PhysicalWalMemberIdentity,
    PhysicalWalObservation, PhysicalWalOpenFailure, PhysicalWalPolicy,
    PhysicalWalReclamationObservation, PhysicalWalReclamationReport, PhysicalWalReservationDenial,
    ProvenNoEffectPhysicalCheckpoint, ProvenNoEffectPhysicalMutation, RedoRecord,
    RejectedDataSettledPhysicalMutationMembers, RejectedPhysicalDurabilityGroup,
    ReleaseCertificateCapacityDenial, RetainedPhysicalRoot, RetainedWalSegment,
    RetainedWalTailLimit, RetirementReleaseProjection, RootNamespaceDurablePhysicalMutationMembers,
    RootPublicationPhysicalMutationMember, RootPublicationPreparedPhysicalMutationMembers,
    RootReplacedPhysicalMutationMembers, SealedPhysicalDurabilityGroupMembers,
    SelectedReleaseHeadDenial, StoreCommitDurability,
    StorePhysicalDurabilityPerformanceReceiptEvidence, SuspendedPhysicalDataDispatch,
    WalAppendedPhysicalMutation, WalBarrierMember, WalDurablePhysicalMutation,
    WalDurablePhysicalMutationMembers, WalRangeReservedPhysicalMutation, WalSegmentByteLimit,
    WalSegmentInventoryLimit, WalTruncationBound,
};
pub(in crate::physical_runtime) use durability::{
    CompletedPhysicalMutationFact, PhysicalMutationAttempt, PhysicalMutationCancellationClass,
    PhysicalMutationCostSnapshot, PhysicalMutationObservationCounters,
    PhysicalMutationRuntimeOwner, PhysicalMutationStartPort, PhysicalMutationTerminalClass,
    PhysicalMutationTerminalFact,
};
pub use identity::{DeclaredStoreRoot, RuntimeIdentity};
pub use instance::{
    PhysicalDurabilityStateReopenFailure, PhysicalStoreAbortOutcome, PhysicalStoreCloseFailure,
    PhysicalStoreCloseFailureCause, PhysicalStoreCloseObservation, PhysicalStoreCloseOutcome,
    PhysicalStoreClosePhase, PhysicalStoreClosePlan, PhysicalStoreCloseStartRefused,
    PhysicalStoreCloseTask, PhysicalStoreCloseTaskPoll, PhysicalStoreCloseTaskReadiness,
    PhysicalWorkExecution, PhysicalWorkRuntimeConstructionFailure,
};
#[cfg(feature = "recovery-runtime-owner")]
pub use integrity::{
    IntegrityAdmittedRecoveryWalFrame, IntegrityAdmittedRecoveryWalSegment,
    IntegrityAdmittedRecoveryWalSegmentBuilder, PhysicalRecoveryWalInventoryBacking,
    RecoveryWalAllocationDenial, RecoveryWalIntegrityAdmissionDenial,
};
pub use integrity::{
    ManagedPhysicalIntegrityScrubHandle, ManagedPhysicalIntegrityScrubProgress,
    ManagedPhysicalIntegrityScrubRequest, PhysicalIntegrityScrubCancellation,
    PhysicalIntegrityScrubCounters, PhysicalIntegrityScrubDeferral,
    PhysicalIntegrityScrubRequestDenial, PhysicalIntegrityScrubResume,
    PhysicalIntegrityScrubSource, PhysicalIntegrityScrubTarget,
    PhysicalIntegrityScrubWindowObservation, PhysicalRootProtocolRoute, ResidentAdmissionCounters,
    RootProtocolAdmissionDenial, RootProtocolRouteCounters,
};
pub(in crate::physical_runtime) use integrity::{
    ResidentAdmissionCounterCells, RootProtocolRouteCounterCells,
};
pub use layout::{
    BlobCatalogPointKeyDenial, DeferredDerivedRetirementCause, LayoutRebuildFailure,
    LayoutRebuildLimits, LayoutRebuildReceipt, PhysicalBTreeIndex, PhysicalBTreePointObservation,
    PhysicalBTreeRangeCursor, PhysicalBTreeRangeEntry, PhysicalBTreeReadCounters,
    PhysicalIndexPointKey, PhysicalIndexPointKeyDenial, PhysicalIndexPrefix, PhysicalIndexRange,
    PhysicalIndexScanBudget, PhysicalIndexScanRequestDenial, PhysicalLayoutAccess,
    PhysicalLayoutAppendFailure, PhysicalLayoutDenial, PhysicalLayoutMaintenanceFailure,
    PhysicalLayoutMaintenanceReceipt, PhysicalLayoutPageReadFailure,
};
pub use lifecycle::LifecycleGeneration;
#[cfg(feature = "recovery-runtime-owner")]
pub use media_ownership::{
    CompletedRecoveryCleanupPhysicalRemoval, DeniedRecoveryCleanupPhysicalRemoval,
    IndeterminateRecoveryCleanupPhysicalRemoval, RecoveryCleanupArtifactRevalidationDenial,
    RecoveryCleanupArtifactRevalidationProgress, RecoveryCleanupRemovalDenialCause,
    RecoveryCleanupRemovalOutcome,
};
pub use media_ownership::{
    FilesystemMediaAdmission, MediaAdmissionDeferred, MediaAdmissionDenial,
    MediaAdmissionInspectionCause, MediaAdmissionInspectionRequired, MediaAdmissionOutcome,
    MediaAdmissionRebindRequired, MediaAdmissionStale, MediaOwnedObservationPhase,
    MediaOwnedPhysicalRuntime, MediaShutdownOutcome, PhysicalMediaObservation,
    PhysicalMediaObserver, RecordServingObservationPhase,
};
pub use observation::{
    LifecycleObservation, ObservationError, ObservationHandle, RootAdmissionObservation,
    RuntimeObservation,
};
pub use ordered_journal::*;
pub use record_serving::PhysicalIntegrityScrubReadDeferral;
pub use record_serving::*;
pub use recovery::{
    PhysicalOpenMode, PhysicalOpenOutcome, RecoveryBlobCatalogReason, RecoveryCheckpointReason,
    RecoveryFailureKind, RecoveryFailureReport, RecoveryMediaReason, RecoveryOutcomeKind,
    RecoveryPolicyDenial, RecoveryPublicationReason, RecoveryReplayReason, RecoveryReportEnvelope,
    RecoverySelectorReason, RecoveryWalReason, RecoveryWorkReason,
};
#[cfg(feature = "recovery-runtime-owner")]
pub use recovery_construction::*;
#[cfg(feature = "recovery-runtime-owner")]
pub use recovery_coordination::{
    AbsentCheckpointWitness, ClosedPhysicalRecoveryCleanup,
    CompletedPhysicalRecoveryCleanupFreshnessRead, CompletedPhysicalRecoveryCleanupRemoval,
    CompletedPhysicalRecoveryFreshReopen, CompletedPhysicalRecoveryPublicationCandidate,
    CompletedPhysicalRecoveryPublicationCommand, CompletedPhysicalRecoveryStagingCommand,
    FundedReadOutcome, FundedRecoveryObservation, FundedRecoveryWalObservations,
    FundedRecoveryWalReadFailure, FundedWalReadStop, PerformedRecoveryPhysicalEffect,
    PhysicalRecoveryCleanupAdmissionDenial, PhysicalRecoveryCleanupAdmissionDenialKind,
    PhysicalRecoveryCleanupCommandStage, PhysicalRecoveryCleanupFreshnessReadDenial,
    PhysicalRecoveryCleanupFreshnessReadDenialKind, PhysicalRecoveryCleanupFreshnessReadOutcome,
    PhysicalRecoveryCleanupFreshnessReadProgress, PhysicalRecoveryCleanupRemovalDenial,
    PhysicalRecoveryCleanupRemovalDenialKind, PhysicalRecoveryCleanupRemovalIndeterminate,
    PhysicalRecoveryCleanupRemovalOutcome, PhysicalRecoveryCoordination,
    PhysicalRecoveryCoordinationAdmissionError, PhysicalRecoveryCoordinationCapacity,
    PhysicalRecoveryFreshReopenCommand, PhysicalRecoveryFreshReopenDenial,
    PhysicalRecoveryFreshReopenDenialKind, PhysicalRecoveryFreshReopenOutcome,
    PhysicalRecoveryFreshReopenStage, PhysicalRecoveryObservationAllocationDenial,
    PhysicalRecoveryPublicationCandidate, PhysicalRecoveryPublicationCandidateMaterialization,
    PhysicalRecoveryPublicationCommand, PhysicalRecoveryPublicationCommandDenial,
    PhysicalRecoveryPublicationCommandDenialKind, PhysicalRecoveryPublicationCommandIndeterminate,
    PhysicalRecoveryPublicationCommandOutcome, PhysicalRecoveryPublicationCommandStage,
    PhysicalRecoveryPublicationSettlementFailure, PhysicalRecoveryQuiescenceObservation,
    PhysicalRecoveryReadAllocation, PhysicalRecoveryRejoinResidentAdmissionDenial,
    PhysicalRecoveryStagingCommand, PhysicalRecoveryStagingCommandDenial,
    PhysicalRecoveryStagingCommandDenialKind, PhysicalRecoveryStagingCommandIndeterminate,
    PhysicalRecoveryStagingCommandOutcome, PhysicalRecoveryStagingCommandStage,
    PhysicalRecoveryStagingMaterialization, PhysicalRecoveryStagingMaterializationEvidence,
    RecoveryCandidateGeneration, RecoveryCheckpointResidueDenial, RecoveryCheckpointResidueOutcome,
    RecoveryCleanupRemovalAction, RecoveryCleanupRemovalOccurrence, RecoveryFreshReopenAction,
    RecoveryFreshReopenOccurrence, RecoveryPhysicalEffectOccurrence, RecoveryPriorObligation,
    RecoveryPublicationCandidateMaterializationAction,
    RecoveryPublicationCandidateMaterializationOccurrence, RecoveryPublicationCandidateOccurrence,
    RecoveryPublicationCandidateSynchronizationAction,
    RecoveryPublicationCandidateSynchronizationOccurrence, RecoveryPublicationOccurrence,
    RecoveryRecordNamespaceSynchronizationAction, RecoveryRootProtocolReplacementAction,
    RecoveryStagingResidueDenial, RecoveryStagingResidueOutcome,
    RecoveryStagingSynchronizationAction, RecoveryStagingSynchronizationOccurrence,
    RecoveryStagingWriteAction, RecoveryStagingWriteOccurrence, RecoveryWalArtifactView,
    RecoveryWalDiscoveryFailureView, RecoveryWalReadFailureView,
    SelectedCheckpointInstallationDenial, SelectedCheckpointPublicationDenial,
    SharedCheckpointAdmissionDenial, SharedRecoveryCheckpoint,
};
#[cfg(feature = "recovery-runtime-owner")]
pub use recovery_freshness::{
    IntegrityAdmittedRecoveryWalFrameView, PhysicalRecoveryFreshnessAuthority,
    PhysicalRecoveryFreshnessPort, PhysicalRecoveryRegisteredSessionAuthority,
    StoreRecoveryBindingFreshness, StoreRecoveryBindingFreshnessSample,
    StoreRecoveryBindingSampleAllocationDenial, StoreRecoveryBindingSampleDenial,
    StoreRecoveryBindingSampleFailure, StoreRecoveryCheckpointBindingAllocationDenial,
    StoreRecoveryCheckpointBindingBasis, StoreRecoveryCheckpointBindingRebuilder,
    StoreRecoveryCleanupAttempt, StoreRecoveryCleanupFreshnessDenial,
    StoreRecoveryCleanupFreshnessFailure, StoreRecoveryCleanupFreshnessSample,
    StoreRecoveryCleanupPlan, StoreRecoveryCleanupPlanAdmissionFailure,
    StoreRecoveryOperationEvidence, StoreRecoveryOperationFate, StoreRecoveryRetiredArtifact,
    StoreRecoveryRetirementObligation, StoreRecoverySamplingBasis, StoreRecoveryWalMember,
    StoreTierEpochActivationObservation,
};
pub use recovery_residency::PhysicalRecoveryRejoinResidentDenial;
#[cfg(feature = "recovery-runtime-owner")]
pub use recovery_yieldpoint::{
    PhysicalRecoveryProcessYieldpoint, PhysicalRecoveryYieldpointStage,
    PhysicalRecoveryYieldpointWaitResult,
};
pub use runtime::AdmittedPhysicalRuntime;
pub use shutdown::{
    AbortedRuntime, ClosedRuntime, ShutdownFenceDenial, ShutdownFlushPolicy, ShutdownReport,
};
pub use stability::{
    PhysicalCheckpointReadProtectionDenial, PhysicalProtectedRootObservation,
    PhysicalReadProtectionDenial, PhysicalReadProtectionDisposition,
    PhysicalReadProtectionObservation, PhysicalReadProtectionObserver,
    PhysicalReadProtectionPolicy, PhysicalReadProtectionShutdown,
};
pub use work::PhysicalEffectRecoveryObligation;
pub use work::{
    AdmittedPhysicalWork, AdmittedPhysicalWorkAuthority, CompletedPhysicalCheckpointAction,
    CompletedPhysicalPublicationEffect, CompletedPhysicalWalBarrier,
    CompletedPhysicalWalReclamationAction, DispatchedPhysicalWork, PhysicalAspectPartition,
    PhysicalBackgroundFamily, PhysicalCheckpointRecoveryAction, PhysicalDispatchCompletion,
    PhysicalDispatchDenial, PhysicalDispatchPlan, PhysicalDispatchRoute, PhysicalEffectIdentity,
    PhysicalEffectObligation, PhysicalExecutorCommand, PhysicalExecutorCommandDenial,
    PhysicalMetadataReadWorkRequest, PhysicalMutationSubmission, PhysicalMutationWorkRequest,
    PhysicalOperationIdentity, PhysicalPublicationEffect, PhysicalReadSubmission,
    PhysicalReadWorkRequest, PhysicalRecoveryJournalCounters, PhysicalSignalAspectBinding,
    PhysicalSignalAspectBindingDigest, PhysicalSignalAspectBindingObservation,
    PhysicalSignalAspectBindingSet, PhysicalSignalAspectDeclaration, PhysicalSignalAspectRole,
    PhysicalSignalProfileIdentity, PhysicalWalAppendScope, PhysicalWalBarrierScope,
    PhysicalWorkAdmission, PhysicalWorkBatchDenial, PhysicalWorkCancellationFailure,
    PhysicalWorkCapacity, PhysicalWorkCapacityDimension, PhysicalWorkCausalObservation,
    PhysicalWorkCausalRecord, PhysicalWorkCompletionPosture, PhysicalWorkConsumerHandle,
    PhysicalWorkCounterSnapshot, PhysicalWorkCounterStage, PhysicalWorkDeclarationDenial,
    PhysicalWorkDrainObservation, PhysicalWorkDurabilityRequirement, PhysicalWorkEffectClass,
    PhysicalWorkEffectFate, PhysicalWorkExecutionBatchOutcome, PhysicalWorkExecutionOutcome,
    PhysicalWorkGeneration, PhysicalWorkHealthRevocation, PhysicalWorkIdentity, PhysicalWorkIntent,
    PhysicalWorkNoEffectEvidence, PhysicalWorkObservation, PhysicalWorkOperationFamily,
    PhysicalWorkPreEffectDenial, PhysicalWorkPressureClass, PhysicalWorkProfileDeclaration,
    PhysicalWorkProfileDenial, PhysicalWorkPublicationResiduePosture,
    PhysicalWorkRecoveryAdmissionCounters, PhysicalWorkRecoveryAdmissionObservation,
    PhysicalWorkRecoveryAdmissionOutcome, PhysicalWorkRecoveryDisposition,
    PhysicalWorkRecoveryIngressRejection, PhysicalWorkRecoveryLocator,
    PhysicalWorkRecoveryObservationSubject, PhysicalWorkRecoveryTarget, PhysicalWorkScope,
    PhysicalWorkSemanticBasis, PhysicalWorkSemanticBasisDenial, PhysicalWorkSemanticPosture,
    PhysicalWorkSettlementEvidence, PhysicalWorkShutdownObservation, PhysicalWorkSignalFamily,
    PhysicalWorkSignalFamilySet, PhysicalWorkSubmissionDeferred, PhysicalWorkSubmissionDenial,
    PhysicalWorkSubmissionFailure, PhysicalWorkSubmissionOutcome, PhysicalWorkSubmissionReceipt,
    PhysicalWorkSubmissionStale, PhysicalWorkTerminalCause, PhysicalWorkTerminalDisposition,
    PhysicalWorkTerminalFailure, PhysicalWorkTerminalObservation, PhysicalWorkTerminalStage,
    PhysicalWorkTicket, ReadyPhysicalWork, ResourceAdmittedPhysicalWork, SettledPhysicalWork,
};
pub(in crate::physical_runtime) use work::{
    PhysicalExecutorDispatch, PhysicalExecutorOutcome, PhysicalPublicationExecutorCommand,
    PhysicalReadExecutorCommand, PhysicalResidencyWritebackCompletion,
    PhysicalResidencyWritebackExecutorCommand, PhysicalRootPublicationWorkAction,
    PhysicalRootPublicationWorkScope, PhysicalWalBarrierExecutorCommand,
    PhysicalWalFrameCompletionBinding, PhysicalWorkSettlement, PhysicalWriteExecutorCommand,
};
#[cfg(all(feature = "recovery-runtime-owner", feature = "test-support"))]
pub use worth_store_physical_backend::filesystem_observation_limit_for_test;
#[cfg(feature = "recovery-runtime-owner")]
pub use worth_store_physical_backend::{
    AdmittedRecoveryFilesystemMedia, AllocatedReadFailure, AllocatedReadOutcome, ArtifactCeiling,
    ArtifactDamage, ArtifactReadOutcome, ArtifactTreeFailureKind,
    ArtifactTreeListingAllocationBoundary, ArtifactTreePathAllocationBoundary,
    BoundedRecoveryFilesystemDiscovery, CompletedRecoveryStagingWrite,
    CompletedScheduledRecoveryReopenRead, CompletedScheduledRecoveryStagingWrite,
    DeniedScheduledRecoveryReopenRead, ExceededFilesystemObservationBound, FilesystemAccessPosture,
    FilesystemHomeDiscard, FilesystemHomeDiscardDenial, FilesystemHomeDiscardStage,
    FilesystemObservationBound, FixedArtifact, GrantOverrun, GrantedRead, GrantedReadStop,
    IndeterminateRecoveryStagingWrite, MediaOwnerIdentity, ObservedRecoveryArtifact,
    ObservedWalArtifact, PageAddress, PhysicalRecoveryMediaGeneration,
    QualifiedPhysicalBackendProfile, QualifiedRecoveryFilesystemMedia, ReadGrant, ReadGranted,
    ReadRefusal, RecoveryDiscoveryAllocationFailure, RecoveryDiscoveryArtifact,
    RecoveryDiscoveryCount, RecoveryDiscoveryCounters, RecoveryDiscoveryFailure,
    RecoveryFilesystemQualificationError, RecoveryReopenReadOutcome,
    RecoveryRootProtocolPublicationDenial, RecoveryRootProtocolPublicationPlan,
    RecoveryStagingIndeterminatePhysical, RecoveryStagingWriteDisposition,
    RecoveryStagingWriteOutcome, RecoveryStorePresence, RecoveryWalObservationIdentity,
    StreamArtifact, Uncharged, UnchargedRead, WalInventoryOutcome, HOME_DISCARD_TOMBSTONE,
};

#[cfg(feature = "certification-test-authority")]
pub mod certification;
pub mod production {
    pub use super::durability::{
        PhysicalCheckpointPauseGate, PhysicalCheckpointStep, PhysicalMutationCheckpoint,
        PhysicalMutationPauseGate,
    };
}
pub use worth_store_buffer_pool::PhysicalResidencyRetirementDenial;
pub use worth_store_physical_backend::{
    BackendCapabilityAdmissionDenial, MediaCounterObserver, MediaCounterSnapshot,
    OwnershipReleaseOutcome, PhysicalDurabilityAdmissionBasis,
};
#[cfg(test)]
pub(crate) mod inline_type_budget;
