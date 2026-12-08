mod admission;
mod checkpoint;
mod closeout;
mod data;
mod deadline_span;
mod evidence_projection;
mod grouping;
mod lifecycle;
mod mutation;
#[cfg(all(
    test,
    feature = "recovery-runtime-owner",
    feature = "certification-test-authority"
))]
pub(in crate::physical_runtime) use mutation::with_conflicting_binding_history;
mod observation;
mod publication;
pub(in crate::physical_runtime) use publication::RetirementClaim;
pub use publication::{ReleaseCertificateCapacityDenial, SelectedReleaseHeadDenial};
mod retention;
mod root_state;
#[cfg(any(test, feature = "recovery-runtime-owner"))]
pub(in crate::physical_runtime) use retention::decode_retirement;
#[cfg(feature = "recovery-runtime-owner")]
pub(in crate::physical_runtime) use retention::payload_is_retirement;
pub(in crate::physical_runtime) use retention::PendingPublicationLease;
pub(in crate::physical_runtime) use retention::PhysicalPublicationAdmission;
pub(in crate::physical_runtime) use retention::PhysicalPublicationAdmissionDenial;
pub(in crate::physical_runtime) use retention::PhysicalRetentionProfile;
pub use retention::PhysicalRetirementDenial;
pub(in crate::physical_runtime) use retention::RetainedByteLease;
pub use retention::RetirementReleaseProjection;
pub(in crate::physical_runtime) use retention::WalPublicationReservation;
pub(in crate::physical_runtime) use retention::{
    checkpoint_covers, plan_reclaim, ProtectedReachSet, ReachWindow, ReclaimCandidate,
};
pub(in crate::physical_runtime) use retention::{
    encode_retirement, unresolved_retirement_holds, unresolved_retirements, DisplacedArtifact,
    RetiredArtifact, RetirementRecord, RetirementRemovalPermit,
};
pub use retention::{PhysicalReclaimBudget, PhysicalReclaimPass, PhysicalReclaimPassEnd};
pub use root_state::{
    plan_extent_copy, truncate_wal_below, CommittedRoot, ExtentCopySourceRoot, MaterializedRoot,
    WalTruncationBound,
};
pub(in crate::physical_runtime) use root_state::{
    DurableLineageLiveness, PhysicalRootNamespaceDurabilityEvidence, SuccessorRootTransition,
    SuccessorRootTransitionDenial,
};
mod settlement;
mod wal;

pub use deadline_span::PhysicalDeadlineSpan;
pub(in crate::physical_runtime) use wal::{DurableMaintenanceReceipt, ScrubWalSpan};

pub use admission::{
    AdmittedPhysicalDurabilityPolicy, CheckpointMemoryLimit,
    ConfiguredPhysicalDurabilityDeclaration, GroupCommitDelay, GroupCommitLimit,
    IdempotencyRetentionGenerations, LiveIdempotencyBindingLimit, PendingUnresolvedMutationLimit,
    PhysicalCheckpointPolicy, PhysicalCheckpointStartDeferred, PhysicalCheckpointStartDenial,
    PhysicalCheckpointStartFailure, PhysicalCheckpointStartOutcome,
    PhysicalCheckpointStartRebindRequired, PhysicalCheckpointStartStale,
    PhysicalDurabilityDeclaration, PhysicalDurabilityDeclarationBuilder,
    PhysicalDurabilityPolicyAdmissionOutcome, PhysicalDurabilityPolicyDeferred,
    PhysicalDurabilityPolicyDenial, PhysicalDurabilityPolicyFailure,
    PhysicalDurabilityPolicyIdentity, PhysicalDurabilityPolicyRebindRequired,
    PhysicalDurabilityPolicyStale, PhysicalIdempotencyPolicy, PhysicalWalPolicy,
    RetainedWalTailLimit, WalSegmentByteLimit, WalSegmentInventoryLimit,
};

pub(in crate::physical_runtime) use admission::{
    bind_policy_to_runtime, PhysicalDurabilityRuntimeOwner, PhysicalDurabilityRuntimeRebind,
    ReopenedPhysicalDurabilityRuntimeOwner,
};
pub(in crate::physical_runtime) use checkpoint::{
    reopen_binding_compaction, select_no_release_marker, CompletedDurableCheckpointWitness,
    NamespaceDurableCheckpointPublication, NamespaceDurablePhysicalBindingCompactionReopen,
    PhysicalCheckpointCaptureFoundation, PhysicalCheckpointRuntimeOwner,
    PhysicalCheckpointWorkPort, ReopenedPhysicalBindingCompaction,
};
pub use checkpoint::{
    CompletedPhysicalCheckpoint, ContiguousRetainedWalTail, IndeterminatePhysicalCheckpoint,
    PhysicalBindingCompactionReopenFailure, PhysicalCheckpointCancellationOutcome,
    PhysicalCheckpointCaptureBasis, PhysicalCheckpointCaptureFailureKind,
    PhysicalCheckpointDeadline, PhysicalCheckpointDisposal, PhysicalCheckpointHandle,
    PhysicalCheckpointIdempotencyKey, PhysicalCheckpointOutcome, PhysicalCheckpointPauseGate,
    PhysicalCheckpointPoll, PhysicalCheckpointProgress, PhysicalCheckpointProgressPhase,
    PhysicalCheckpointProvenNoEffectCause, PhysicalCheckpointRequest, PhysicalCheckpointShutdown,
    PhysicalCheckpointStep, PhysicalCheckpointSubmission, ProvenNoEffectPhysicalCheckpoint,
    RetainedWalSegment,
};
pub(in crate::physical_runtime) use closeout::PhysicalIdempotencyCloseoutDenial;
pub use closeout::{
    PhysicalArtifactResidueClassification, PhysicalDurabilityCloseoutDenial,
    PhysicalDurabilityCloseoutOutcome, PhysicalDurabilityRecoveryHandoff,
    PhysicalRecoveryAllocationAdmission, PhysicalRecoveryAttemptBindingFact,
    PhysicalRecoveryCheckpointBasis, PhysicalRecoveryCompletedMutationFact,
    PhysicalRecoveryOperationFact, PhysicalRecoveryOperationFate,
    PhysicalRecoveryOperationFateCounts, PhysicalRecoveryOperationFates, PhysicalRecoveryRootBasis,
    PhysicalRecoveryWalAttemptBinding, PhysicalRecoveryWalSegment, PhysicalRecoveryWalTail,
};
pub(in crate::physical_runtime) use data::{
    join_dispatched_data, CompletionBoundPhysicalDataSettlement, PhysicalDataPlanBindingDenial,
    PreparedPhysicalDataFrame, PreparedPhysicalDataPlan, WalBoundPhysicalDataFrame,
    WalBoundPhysicalDataPlan,
};
pub use data::{
    CertifiedPriorPageBasis, CertifiedPriorPageImage, IndeterminatePhysicalDataDispatch,
    PageWalBasis, PhysicalDataDispatchFailureCause, PhysicalDataDispatchOutcome,
    PhysicalDataEffectSettlement, PhysicalDataEffectSource, PhysicalDataFrameIdentity,
    PhysicalDataFrameKind, PhysicalDataFrameSubject, PhysicalDataSettlementFailureCause,
    PhysicalDataSettlementOutcome, PhysicalExtentCopySettlementObservation, PhysicalRedoLsn,
    PhysicalRedoTargetClaim, SuspendedPhysicalDataDispatch,
};
pub use evidence_projection::{
    lower_physical_durability_performance_receipt, CheckpointPerformanceExpectation,
    CloseoutPerformanceExpectation, GroupCommitPerformanceExpectation,
    IdempotencyPerformanceExpectation, PageBasisPerformanceExpectation,
    PhysicalDurabilityPerformanceClaim, PhysicalDurabilityPerformanceContract,
    PhysicalDurabilityPerformanceEvidenceDenial, PhysicalDurabilityPerformanceSummary,
    PhysicalIoPerformanceExpectation, PhysicalMutationPerformanceEvidence,
    PhysicalQueuePerformanceExpectation, PhysicalTrafficPerformanceExpectation,
    StorePhysicalDurabilityPerformanceReceiptEvidence,
};
#[cfg(test)]
pub(in crate::physical_runtime) use grouping::reopened_membership_digest;
pub(in crate::physical_runtime) use grouping::reopened_membership_digest_fields;
pub use grouping::{
    AdmittedPhysicalDurabilityGroup, AdmittedPhysicalDurabilityGroupMember,
    DataSettledPhysicalMutationMembers, IndeterminatePhysicalWalGroupBarrier,
    PhysicalDataSettledGroupAdmissionOutcome, PhysicalDataSettledGroupDenial,
    PhysicalDurabilityGroupAdmissionDenial, PhysicalDurabilityGroupAdmissionOutcome,
    PhysicalDurabilityGroupBasis, PhysicalDurabilityGroupIdentity,
    PhysicalDurabilityGroupMemberBinding, PhysicalDurabilityGroupSealingDenial,
    PhysicalGroupMemberOrdinal, PhysicalGroupQueueAdmissionTick, PhysicalWalBarrierSettlement,
    PhysicalWalGroupBarrierDeclaration, PhysicalWalGroupBarrierDeclarationDenial,
    PhysicalWalGroupBarrierFailureCause, PhysicalWalGroupBarrierOutcome,
    PhysicalWalGroupBarrierSettlement, RejectedDataSettledPhysicalMutationMembers,
    RejectedPhysicalDurabilityGroup, SealedPhysicalDurabilityGroupMembers, WalBarrierMember,
    WalDurablePhysicalMutationMembers,
};
pub(in crate::physical_runtime) use grouping::{
    CompletionBoundPhysicalWalBarrierSettlement, PhysicalDurabilityGroupSealingFailure,
    PhysicalDurabilityGroupingRuntimeAuthority, PhysicalDurabilityGroupingRuntimeOwner,
    PhysicalWalGroupBarrierPort,
};
pub use lifecycle::PhysicalMutationShutdown;
pub(in crate::physical_runtime) use lifecycle::{
    ExistingPhysicalMutationObservation, PhysicalMutationCostSnapshot,
    PhysicalMutationRuntimeOwner, PhysicalMutationStartPort, PhysicalMutationTerminalState,
};
pub use lifecycle::{PhysicalMutationCheckpoint, PhysicalMutationPauseGate};
#[cfg(feature = "certification-test-authority")]
pub use lifecycle::{
    PhysicalMutationCheckpoint as CertificationPhysicalMutationCheckpoint,
    PhysicalMutationPauseGate as CertificationPhysicalMutationPauseGate,
};
pub(in crate::physical_runtime) use mutation::PhysicalBindingDecodingContext;
pub(in crate::physical_runtime) use mutation::{
    rebuild_idempotency, AdmittedPhysicalMutation, AllocatedPhysicalMutationAttemptBinding,
    CompletedPhysicalMutationFact, PersistedPhysicalMutationAttemptBinding,
    PhysicalMutationAttempt, PhysicalMutationBindingCompactionCutover,
    PhysicalMutationBindingCompactionRuntimeAuthority, PhysicalMutationDurabilityRequest,
    PhysicalMutationFingerprintInput, PhysicalMutationGroupSealingBinding,
    PhysicalMutationIdempotencyGroupSealDenial, PhysicalMutationIdempotencyRegistryAdmission,
    PhysicalMutationIdempotencyRegistryAdmissionError, PhysicalMutationIdempotencyRegistryDenial,
    PhysicalMutationIdempotencyRuntimeAuthority, PhysicalMutationIdempotencyRuntimeOwner,
    PhysicalMutationOperationFamily, PhysicalMutationPayloadDigest,
    PhysicalMutationPreSealCancellationDenial, PhysicalMutationRequestScope,
    PhysicalMutationSecurityBasis, PhysicalMutationTerminalFact,
    PhysicalMutationTerminalizationDenial, PhysicalMutationUnresolvedBindingObservation,
    PhysicalOriginalDropCompleted, PhysicalOriginalDropNoEffect,
    PhysicalRecoveredOriginalDropNoDurableEffect, RebuiltPhysicalMutationIdempotency,
    SettledPhysicalMutationBasis, WalCommitRequirement, WalRangeReservedPhysicalMutationBasis,
};
pub use mutation::{
    AchievedDurability, CompletedPhysicalMutation, DataDispatchedPhysicalMutation,
    DataSettledPhysicalMutation, PhysicalIdempotencyReopenFailure,
    PhysicalMutationBindingCompaction, PhysicalMutationCancellationOutcome,
    PhysicalMutationDeadline, PhysicalMutationHandle, PhysicalMutationIdempotencyIssuanceDenial,
    PhysicalMutationIdempotencyKey, PhysicalMutationIdempotencyKeyIdentity,
    PhysicalMutationIdempotencyLease, PhysicalMutationIdempotencyMaterial,
    PhysicalMutationIdentity, PhysicalMutationOutcome, PhysicalMutationPoll,
    PhysicalMutationProgress, PhysicalMutationProgressPhase, PhysicalMutationRequest,
    PhysicalMutationRequestFingerprint, PhysicalMutationTerminalObservation,
    PhysicalNamespaceDurableCheckpointGeneration, RootNamespaceDurablePhysicalMutationMembers,
    RootPublicationPhysicalMutationMember, RootPublicationPreparedPhysicalMutationMembers,
    RootReplacedPhysicalMutationMembers, StoreCommitDurability, WalAppendedPhysicalMutation,
    WalDurablePhysicalMutation, WalRangeReservedPhysicalMutation,
};
#[cfg(feature = "recovery-runtime-owner")]
pub(in crate::physical_runtime) use mutation::{
    DecodedPhysicalMutationBindingRecord, PersistedPhysicalMutationFate,
    PhysicalBindingCompactionRecordDecodeDenial, PhysicalPersistedBindingDecodeDenial,
};
pub(in crate::physical_runtime) use mutation::{
    TerminalHeadNoRetryClaim, TerminalHeadRetryClaimDenial,
};
pub use observation::PhysicalMutationObservation;
pub use observation::{PhysicalDurabilityObservation, PhysicalDurabilityReopenObservation};
pub(in crate::physical_runtime) use observation::{
    PhysicalMutationCancellationClass, PhysicalMutationObservationCounters,
    PhysicalMutationTerminalClass,
};
#[cfg(feature = "certification-test-authority")]
pub use publication::CertificationReleaseHeadObservation;
#[cfg(feature = "recovery-runtime-owner")]
pub(in crate::physical_runtime) use publication::RecoveredReleaseLedgerDenial;
pub(in crate::physical_runtime) use publication::SupersededCommittedFrames;
pub(in crate::physical_runtime) use publication::{
    publish_manifest_residue_candidate, publish_retirement_candidate, replace_root_candidate,
    synchronize_root_namespace, AdmittedFailedIngestDrop, AdmittedManifestResidueRetirement,
    AdmittedReleasedGenerationDrop, CheckpointCertificateFrame, CheckpointCustodyCandidate,
    CheckpointCustodyDenial, CheckpointCustodyOrigin, CleanReopenCheckpointCustody,
    CommittedDrainDelegation, CommittedInstallFence, CommittedRootDelta, CommittedRootInstallation,
    CommittedRootMembers, ManifestResidueDisplacement, ManifestResidueProof,
    NamespaceDurableManifestResidueRoot, NamespaceDurableRetirementRoot,
    PhysicalBlobReclaimAdmissionDenial, PhysicalBlobSessionClaim, PhysicalBlobSessionClaimDenial,
    PhysicalBlobTerminalAdmissionDenial, PhysicalCurrentRootOwner, PhysicalReclaimAttempt,
    PhysicalReconciledReclaimDescriptorFate, PhysicalRootPublicationIdentity,
    PhysicalRootPublicationPreparationFailure, PhysicalRootPublicationPreparationNotStartedCause,
    PhysicalRootPublicationTransition, PhysicalRootPublicationWorkFailure,
    PhysicalRootPublicationWorkPort, PreparedRecoveredCheckpointCustody,
    ReleaseCertificateCapacityLease, ReleaseHeadCapacityCharge, ReleasedDropSourceCaptureDenial,
    RootCandidateSynchronizationFailure, SelectedCheckpointCustodySnapshot,
    SelectedOriginalDropProof, SelectedReleaseHeadBasis, ServingCheckpointCustody,
};
#[cfg(feature = "certification-test-authority")]
pub(in crate::physical_runtime) use publication::{
    publish_tier_epoch_candidate, NamespaceDurableTierEpochRoot,
};
pub(in crate::physical_runtime) use publication::{
    AdmittedTerminalHeadRetirement, CheckpointAttestedTerminalHead, PublicationStateLockHeld,
    TerminalHeadAttestationDenial, TerminalHeadPublicationExcluded,
    TerminalHeadRetirementAdmissionDenial, TerminalHeadRetirementAuthority,
};
#[cfg(any(test, feature = "certification-test-authority"))]
pub use publication::{CertificationReadRootCapturePauseGate, CertificationReadRootCaptureStage};
pub use publication::{
    CompletedPhysicalRootPublication, IndeterminatePhysicalCurrentRootAdvance,
    IndeterminatePhysicalRootNamespaceDurability, IndeterminatePhysicalRootPublicationPreparation,
    IndeterminatePhysicalRootReplacement, PhysicalCurrentRootAdvanceFailureCause,
    PhysicalCurrentRootAdvanceOutcome, PhysicalRootCandidateSynchronizationFailureCause,
    PhysicalRootCandidateWriteFailureCause, PhysicalRootCandidateWriteFailurePosture,
    PhysicalRootNamespaceDurabilityFailureCause, PhysicalRootNamespaceDurabilityNotStarted,
    PhysicalRootNamespaceDurabilityOutcome, PhysicalRootPublicationMemberIdentity,
    PhysicalRootPublicationPreparationFailureCause, PhysicalRootPublicationPreparationNotStarted,
    PhysicalRootPublicationPreparationOutcome, PhysicalRootPublicationTransitionDenial,
    PhysicalRootPublicationWorkFailureCause, PhysicalRootReplacementFailureCause,
    PhysicalRootReplacementNotStarted, PhysicalRootReplacementOutcome, RetainedPhysicalRoot,
};
pub use settlement::{
    CompletedUnobservedPhysicalMutation, IndeterminatePhysicalMutation,
    PhysicalMutationAcknowledgment, PhysicalMutationCompletedBreadth,
    PhysicalMutationIndeterminateStage, PhysicalMutationPreSealAdmissionDetail,
    PhysicalMutationProvenNoEffectCause, PhysicalMutationRootPreparationFailure,
    PhysicalRootPreparationEffectPosture, ProvenNoEffectPhysicalMutation,
};
#[cfg(test)]
pub(in crate::physical_runtime) use wal::RetainedWalHistory;
pub(in crate::physical_runtime) use wal::{
    reopen_wal_inventory, CompletionBoundPhysicalWalAppendSettlement, PhysicalWalAppendPort,
    PhysicalWalBindingReopenCutoff, PhysicalWalReclamationFoundation, PhysicalWalReclamationOwner,
    PhysicalWalRuntimeOwner, ReopenedWalPublicationGroup, ReservedPhysicalWalGroupMembers,
    RetainedWalReleaseEvidence, ScheduledMaintenanceDenial,
};
pub use wal::{
    CanonicalRedoRecords, IndeterminatePhysicalWalGroupAppend, PhysicalWalAppendDeclaration,
    PhysicalWalAppendFailureCause, PhysicalWalAppendSettlement, PhysicalWalFrameWriteDisposition,
    PhysicalWalGroupAppendContinuation, PhysicalWalGroupAppendFailureCause,
    PhysicalWalGroupAppendOutcome, PhysicalWalMemberBasis, PhysicalWalMemberIdentity,
    PhysicalWalObservation, PhysicalWalOpenFailure, PhysicalWalReclamationObservation,
    PhysicalWalReclamationReport, PhysicalWalReservationDenial, RedoRecord,
};

pub(in crate::physical_runtime) use mutation::ManagedPublicationRegistration;
#[cfg(test)]
#[path = "mod_inline_type_budget.rs"]
pub(crate) mod inline_type_budget;
