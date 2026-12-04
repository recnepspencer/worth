//! Primary Graph application contracts.
pub use crate::domain_computation::primary_graph::query_obligations::{
    QueryColdReleaseTerminal, QueryConditionalDecision, QueryConditionalOriginal,
    QueryConditionalPosture, QueryManagedExecutionRelease, QueryManagedRunObligation,
    QueryManagedRunPosture, QueryManagedRunRecovery, QueryManagedRunResources,
};
pub use crate::domain_computation::primary_graph::WorthQueryOriginalOperationDenial;
mod controls;
mod inbound_completion;
mod managed_cleanup;
mod managed_index;
mod mutation_handler;
mod native_refusals;
mod product;
mod read_denials;
mod resources;
pub use crate::domain_computation::application_aftermath::{
    WorthQueryPreImageRetentionDenial, WorthQueryRelationPreImageDenial,
    WorthQueryRelationPreImageFailure,
};
pub use crate::domain_computation::primary_graph::application_attempt::WorthQuerySignedCreationPreparationDenial;
#[doc(hidden)]
pub use crate::domain_computation::primary_graph::FragmentReadable;
pub use crate::domain_computation::primary_graph::{
    AdmittedContent, BeforeBasis, CandidateEntity, ContentReadDenial, ContentWriteDenial,
    CurrentBasis, FragmentDenial, InspectProjectionReader, Inspecting, ObservedEntity,
    ObservedTarget, Reading, RelationalContentDenial, RelationalContentRejection, View,
    WorthQueryApplicationProjectionAuthority, WorthQueryFeatureLinks, WorthQueryFeatureLinksDenial,
    WorthQueryFeatureLinksReading, WorthQueryFeatureOutputChange, WorthQueryFeatureRefresh,
    WorthQueryFeatureRefreshSchedule, WorthQueryReading, WorthQueryReadingDenial,
    WorthQueryReadingDisclosure, WorthQueryReadingMemo, WorthQueryReadingMeta,
    WorthQueryReadingRegistrationDenial, WorthQueryReadingTable, WorthQuerySessionReading,
    WorthQuerySessionReadingDenial, WorthQuerySimpleReading, Writing,
};
pub use crate::domain_computation::{
    WorthQueryInvariantExecutionDenialKind, WorthQueryInvariantExecutionFailure,
    WorthQueryInvariantExecutionFailurePosture, WorthQueryPreparedProviderSession,
    WorthQueryProductUnpublishedRecoveryFailure, WorthQueryProductUnpublishedRecoveryReleaseDenial,
    WorthQueryProductUnpublishedRecoveryReleaseFailure, WorthQueryProviderSessionFailure,
    WorthQueryRecoveredProductReleaseDenial,
};
/// Read-only aggregate lineage vocabulary and original commit occurrence diagnostics.
pub use worth_foundational::facade::AggregateLineageKind;
/// Original Native commit occurrence; lineage diagnostics grant no authority.
/// The receipt vocabulary also describes typed correction-source coordinates.
pub use worth_relational::facade::history::{
    BranchId, CommitId, RelationalAuthoredWriteDenial, RelationalCommitReceipt,
};
pub use worth_relational::facade::identity::VersionId;
include!("primary_graph/contract_exports.rs");

pub use worth_relational::facade::{
    indexes::{
        DerivedIndexDiscardDenial, DerivedIndexDiscardOutcome, DerivedIndexDiscardRequest,
        DerivedIndexId,
    },
    lineage::{LineageEventKind, LineageEventRecord},
    mvcc::{
        CompanionPreflightStop, RelationalOperationInterruption, RelationalPublicationDeferred,
        RelationalPublicationDenial, RelationalPublicationReadDependencyDenial,
    },
    publication::{AuthoredRetirementRefusal, RecordStructuralChange},
    runtime::{
        HistoricalVisibilityDenial, RelationalProjectionContractDenial, StructuralWalkDenialKind,
    },
    storage::{
        RelationalStorageSubject, RelationalStorageUnavailable, RelationalStorageUnavailableCause,
    },
    transactions::RelationalExecutionDenialCause,
};

pub use crate::domain_computation::primary_graph::{
    compute_admitted_request_binding_digest, compute_resume_anchor_proof, one_of_heap_bytes,
    DerivedEntityNames, DerivedGroupNames, DerivedNoNames, DerivedProjectionNames,
    ExecutionRequest, KnownProjectedHeapBytes, ProjectionNameRequirement, ProjectionNames,
    ProjectsPersistentNames, VerificationCapacityStop, WholeResultLiveStageForTest,
    WorthQueryAdmittedApplicationCapabilityAccess,
    WorthQueryAdmittedApplicationConditionalDefinition,
    WorthQueryAdmittedApplicationHistoryCapture, WorthQueryAdmittedApplicationOperation,
    WorthQueryAdmittedApplicationQueryControls, WorthQueryAdmittedApplicationQueryPlan,
    WorthQueryAdmittedDisclosedApplicationResult, WorthQueryAdmittedInboundOccurrence,
    WorthQueryAdmittedOutputDemand, WorthQueryAdmittedProgramMigration,
    WorthQueryAftermathCausalityReadDenial, WorthQueryAggregateIdentity,
    WorthQueryAggregateLineage, WorthQueryAggregateLineageEvent,
    WorthQueryApplicationAttemptDenial, WorthQueryApplicationAttemptDenialKind,
    WorthQueryApplicationAuthorizationExplanationCause,
    WorthQueryApplicationAuthorizationWorkEvidence, WorthQueryApplicationBasisObservation,
    WorthQueryApplicationBasisObserver, WorthQueryApplicationBasisReleaseOutcome,
    WorthQueryApplicationBasisSelectionIdentity, WorthQueryApplicationBatchReadDenial,
    WorthQueryApplicationBatchResult, WorthQueryApplicationClosureEvidenceEntry,
    WorthQueryApplicationCommitAuthorityBinding, WorthQueryApplicationCommitDeferred,
    WorthQueryApplicationCommitDeferredKind, WorthQueryApplicationCommitDenial,
    WorthQueryApplicationCommitDenialKind, WorthQueryApplicationCommitDenialStage,
    WorthQueryApplicationCommitOutcome, WorthQueryApplicationCommitOutcomeIdentity,
    WorthQueryApplicationCommitPublicationSource, WorthQueryApplicationCommitReceipt,
    WorthQueryApplicationCommitRecoveryKind, WorthQueryApplicationCommitTerminalEvidence,
    WorthQueryApplicationCommitTerminalKind, WorthQueryApplicationCommittedChanges,
    WorthQueryApplicationConditionalDefinitionAdmissionDenial,
    WorthQueryApplicationContinuationDenial, WorthQueryApplicationContinuationDenialKind,
    WorthQueryApplicationContinuationPageResult, WorthQueryApplicationCreatedRelation,
    WorthQueryApplicationDependentOutputConnection, WorthQueryApplicationDisclosed,
    WorthQueryApplicationDisclosureDecisionFact, WorthQueryApplicationDisclosureOutcome,
    WorthQueryApplicationDisclosureOutcomeIdentity, WorthQueryApplicationDisclosureReceipt,
    WorthQueryApplicationDisclosureReceiptPosture, WorthQueryApplicationDiscoveredOutputConnection,
    WorthQueryApplicationEffectEntity, WorthQueryApplicationEffectProgram,
    WorthQueryApplicationEffectProgramBuilder, WorthQueryApplicationEntityIdentity,
    WorthQueryApplicationEntityKey, WorthQueryApplicationEntityKeyDenial,
    WorthQueryApplicationEntitySeed, WorthQueryApplicationHistoryCaptureLimits,
    WorthQueryApplicationHistoryCaptureResult, WorthQueryApplicationHistoryCursor,
    WorthQueryApplicationHistoryDenial, WorthQueryApplicationHistoryEntry,
    WorthQueryApplicationHistoryPage, WorthQueryApplicationHistoryPageLimits,
    WorthQueryApplicationIdempotencyBinding, WorthQueryApplicationIdempotencyResolution,
    WorthQueryApplicationIdempotencyResolutionDenial,
    WorthQueryApplicationIdempotencyResolutionDenialKind,
    WorthQueryApplicationInvariantProjectionAuthority,
    WorthQueryApplicationInvariantProjectionReader,
    WorthQueryApplicationInvariantProjectionSnapshot, WorthQueryApplicationLandedCommit,
    WorthQueryApplicationLiveCauseDenialKind, WorthQueryApplicationLiveCloseOutcome,
    WorthQueryApplicationLiveControlDenial, WorthQueryApplicationLiveControls,
    WorthQueryApplicationLiveDeliveryCloseReceipt, WorthQueryApplicationLiveLease,
    WorthQueryApplicationLiveOpenDenial, WorthQueryApplicationLiveOpenDenialKind,
    WorthQueryApplicationLiveOutcome, WorthQueryApplicationLiveOverflow,
    WorthQueryApplicationLiveUpdate, WorthQueryApplicationManagedCleanupFailure,
    WorthQueryApplicationOmission, WorthQueryApplicationOneShotDenial,
    WorthQueryApplicationOneShotDenialKind, WorthQueryApplicationOneShotResult,
    WorthQueryApplicationOperationInvariantProjectionReader,
    WorthQueryApplicationOperationInvariantProjectionSnapshot,
    WorthQueryApplicationOutputDemandDisclosure, WorthQueryApplicationOutputDemandSource,
    WorthQueryApplicationOutputEntity, WorthQueryApplicationOutputFamilyEntry,
    WorthQueryApplicationOutputPosture, WorthQueryApplicationOutputProjectionDenial,
    WorthQueryApplicationPrerequisiteOutputConnection, WorthQueryApplicationPrincipalIdentity,
    WorthQueryApplicationPrincipalKey, WorthQueryApplicationPrincipalKeyDenial,
    WorthQueryApplicationProductBranchCloseDenial, WorthQueryApplicationProductBranches,
    WorthQueryApplicationProjection, WorthQueryApplicationProjectionDenial,
    WorthQueryApplicationProjectionDenialKind, WorthQueryApplicationProjectionRow,
    WorthQueryApplicationProjectionRows, WorthQueryApplicationQueryAccessContext,
    WorthQueryApplicationQueryAccessReceipt, WorthQueryApplicationQueryAdmissionDenial,
    WorthQueryApplicationQueryAdmissionDenialKind, WorthQueryApplicationQueryBasisPosture,
    WorthQueryApplicationQueryBatchAdmission, WorthQueryApplicationQueryBatchReadPlan,
    WorthQueryApplicationQueryBatchResourceDenial, WorthQueryApplicationQueryComponent,
    WorthQueryApplicationQueryComponents, WorthQueryApplicationQueryConsistency,
    WorthQueryApplicationQueryContinuation, WorthQueryApplicationQueryFreshness,
    WorthQueryApplicationQueryOmissionPosture, WorthQueryApplicationQueryOrbit,
    WorthQueryApplicationQueryResumeControls, WorthQueryApplicationQueryRootPathStepRead,
    WorthQueryApplicationQueryWorkEvidence, WorthQueryApplicationReadAttempt,
    WorthQueryApplicationReadObservation, WorthQueryApplicationRelationSeed,
    WorthQueryApplicationRequiredOutputConnection, WorthQueryApplicationRequiredOutputSource,
    WorthQueryApplicationRetainedCommitOutcome, WorthQueryApplicationRootWindow,
    WorthQueryApplicationRootWindowBoundary, WorthQueryApplicationRootWindowPage,
    WorthQueryApplicationRootWindowProgress, WorthQueryApplicationSourceAdjacencyEndpoints,
    WorthQueryApplicationStaleAttempt, WorthQueryApplicationTypedClosureEvidence,
    WorthQueryApplicationTypedOutputCorrespondence, WorthQueryApplicationUncommitted,
    WorthQueryApplicationUnobservedWrite, WorthQueryApplicationUnresolvedCommitEvidence,
    WorthQueryApplicationWholeResultLiveLease, WorthQueryApplicationWholeResultLiveOutcome,
    WorthQueryApplicationWholeResultLiveSnapshot, WorthQueryApplicationWholeResultLiveUpdate,
    WorthQueryApprovedElevation, WorthQueryAuthenticatedInboundOccurrence,
    WorthQueryAuthenticatedPrincipal, WorthQueryBoundSourceExpectation,
    WorthQueryBranchAdoptionActivationDenial, WorthQueryBranchAdoptionPreparationDenial,
    WorthQueryBranchAdoptionPublicationOutcome, WorthQueryBranchAdoptionReadmissionDenial,
    WorthQueryBranchAdoptionRecovery, WorthQueryBranchAdoptionRecoveryDenial,
    WorthQueryBranchAdoptionRecoveryFailure, WorthQueryBranchAdoptionRecoveryOutcome,
    WorthQueryBranchAdoptionRecoveryReleaseFailure, WorthQueryBranchSetAdoptionAdvanceDenial,
    WorthQueryBranchSetAdoptionCancellation, WorthQueryBranchSetAdoptionCloseDenial,
    WorthQueryBranchSetAdoptionPreparationDenial, WorthQueryBranchSetAdoptionProgress,
    WorthQueryBranchSetAdoptionRecovery, WorthQueryBranchSetAdoptionRecoveryFailure,
    WorthQueryBranchSetAdoptionRecoveryOutcome, WorthQueryBranchSetAdoptionRecoveryReleaseFailure,
    WorthQueryBranchSetAdoptionResumeDenial, WorthQueryBranchSetAdoptionResumeFailure,
    WorthQueryBridgeGranularDeliveryCounters, WorthQueryCapabilityRevocationProgram,
    WorthQueryCapturedApplicationHistorySubjects, WorthQueryClosedBranchSetAdoption,
    WorthQueryCommittedDispatchOutboxObservation, WorthQueryCommittedDispatchOutboxReadDenial,
    WorthQueryCommittedDispatchOutboxReadWork, WorthQueryCommittedProductPublication,
    WorthQueryCompleteApplicationReadSet, WorthQueryCompletedGeneratedOutputReconstruction,
    WorthQueryCompletedInvariantProjection, WorthQueryCompletedOperationInvariantProjection,
    WorthQueryCompletedOriginalReadOutputs, WorthQueryCompletedReadOutputs,
    WorthQueryCompletedRequiredOutputs, WorthQueryConditionalApplicationRuntimeInstallation,
    WorthQueryConditionalAuthoritativeDeliveryFailure, WorthQueryConditionalClockHandle,
    WorthQueryConditionalClockObservationDenial, WorthQueryConditionalClockObservationDenialKind,
    WorthQueryConditionalClockObservationFailure, WorthQueryConditionalClockObservationFailureKind,
    WorthQueryConditionalClockObservationOutcome, WorthQueryConditionalClockObservationPort,
    WorthQueryConditionalClockObservationReceipt, WorthQueryConditionalDefinitionPublicationDenial,
    WorthQueryConditionalDefinitionPublicationOutcome, WorthQueryConditionalExecutionCause,
    WorthQueryConditionalExecutionProvenance, WorthQueryConditionalExecutionTerminal,
    WorthQueryConditionalOriginalResolution, WorthQueryConditionalReentryFailure,
    WorthQueryConditionalRuntimeInspection, WorthQueryConditionalRuntimeInstallationDenial,
    WorthQueryConditionalRuntimeInstallationDenialKind, WorthQueryConditionalRuntimeLifecycleProbe,
    WorthQueryConditionalRuntimeReinstallationReceipt, WorthQueryConditionalSignalDecision,
    WorthQueryConditionalSignalSubscriptionDenial, WorthQueryConditionalWritebackSource,
    WorthQueryCorrectionDerivationDenial, WorthQueryCorrectionOutputProjectionDenial,
    WorthQueryCorrectionRestoredSupportDenial, WorthQueryCorrectionSelectionDenial,
    WorthQueryCorrelatedInboundOccurrence, WorthQueryCurrentBodyRequirementAssessment,
    WorthQueryCurrentOutputDenial, WorthQueryCurrentOutputDenialKind,
    WorthQueryCurrentOutputSelection, WorthQueryDelegationActivationProgram,
    WorthQueryDependentPairReadContext, WorthQueryDerivedPairReadPlans,
    WorthQueryDiscoveredRetentionControlDenial, WorthQueryDiscoveredRetentionReservationForTest,
    WorthQueryDurableDispatchRecordDenial, WorthQueryElevationApprovalAuthorizationDenial,
    WorthQueryElevationApprovalOutcome, WorthQueryElevationApprovalProgram,
    WorthQueryElevationCloseAuthorizationDenial, WorthQueryElevationCloseOutcome,
    WorthQueryElevationCloseProgram, WorthQueryElevationClosureKind,
    WorthQueryElevationRequestOutcome, WorthQueryElevationRequestProgram,
    WorthQueryEntityResolutionDenial, WorthQueryEntityResolutionDenialKind,
    WorthQueryEntityResolutionRefusalKind, WorthQueryExecutionLeaseDenial,
    WorthQueryExternalDispatchAttemptDenial, WorthQueryExternalDispatchPreparationDenial,
    WorthQueryExternalRedispatchDenial, WorthQueryExternalTransportInstallationDenial,
    WorthQueryFulfilledRequiredRoot, WorthQueryGeneratedEntity,
    WorthQueryGeneratedOutputInvariantAdmissionDenial,
    WorthQueryGeneratedOutputPublicationNoEffect,
    WorthQueryGeneratedOutputPublicationNoEffectCause, WorthQueryGeneratedOutputReconstruction,
    WorthQueryGeneratedOutputReconstructionDenial, WorthQueryGeneratedOutputReconstructionFailure,
    WorthQueryGeneratedOutputRestorationFailure, WorthQueryGeneratedOutputRestorationFailureCause,
    WorthQueryGeneratedOutputRestorationReceipt, WorthQueryGeneratedOutputRestorationRecovery,
    WorthQueryGeneratedOutputRestorationRecoveryFailure,
    WorthQueryGeneratedOutputRestorationRecoveryStage, WorthQueryGeneratedOutputSuspensionDenial,
    WorthQueryGeneratedOutputSuspensionFailure, WorthQueryGeneratedOutputSuspensionRecovery,
    WorthQueryGeneratedOutputSuspensionRecoveryFailure,
    WorthQueryGeneratedOutputSuspensionRecoveryStage,
    WorthQueryGovernedTemporalOperationAuthorization, WorthQueryGovernedTemporalQueryAuthorization,
    WorthQueryGranularInvalidationCoverage, WorthQueryGranularInvalidationDeliveryBatch,
    WorthQueryGranularInvalidationInstallation, WorthQueryGranularInvalidationObservation,
    WorthQueryGranularSourceReadBasis, WorthQueryGranularTransportMergeDenial,
    WorthQueryInspectedOperationInvariantProjection, WorthQueryInvariantAggregate,
    WorthQueryInvariantAggregateDenial, WorthQueryInvariantAggregateDenialKind,
    WorthQueryInvariantDecisionPlanDenial, WorthQueryInvariantDecisionPlanDenialKind,
    WorthQueryInvariantDerivedMemberRelation, WorthQueryInvariantDerivedRelation,
    WorthQueryInvariantDerivedWalk, WorthQueryInvariantDerivedWalkStep,
    WorthQueryInvariantEntityIdentity, WorthQueryInvariantGraphComponent,
    WorthQueryInvariantGraphMember, WorthQueryInvariantMutationTarget,
    WorthQueryInvariantProjectionComponent, WorthQueryInvariantProjectionDenial,
    WorthQueryInvariantProjectionDenialKind, WorthQueryInvariantProjectionOrbit,
    WorthQueryInvariantProjectionTraversalDenial, WorthQueryInvariantProjectionTraversalDenialKind,
    WorthQueryInvariantProjectionWalk, WorthQueryInvariantProjectionWalkIter,
    WorthQueryInvariantProjectionWalkStep, WorthQueryInvariantProjectionWork,
    WorthQueryInvariantRelation, WorthQueryKeyedEntityOutcome, WorthQueryKeyedEntityRefusal,
    WorthQueryManagedApplicationRecoveryDenial, WorthQueryManagedApplicationRecoveryOutcome,
    WorthQueryManagedApplicationRecoveryPerformed,
    WorthQueryManagedDerivedCollectionBatchRefreshDenial, WorthQueryManagedDerivedMemberToken,
    WorthQueryManagedDerivedStorageQuote, WorthQueryManagedDerivedValue,
    WorthQueryManagedDerivedView, WorthQueryManagedDerivedViewDenial,
    WorthQueryManagedDerivedViewKey, WorthQueryManagedDerivedViewReconciliation,
    WorthQueryManagedDerivedViewSnapshot, WorthQueryMandatoryReview,
    WorthQueryMandatoryReviewAuthorizationDenial, WorthQueryMandatoryReviewOutcome,
    WorthQueryMandatoryReviewProgram, WorthQueryMutationHandlerExecutionReport,
    WorthQueryMutationHandlerProjectionWork, WorthQueryMutationHandlerWork,
    WorthQueryMutationPreconditionComparisonEvidence, WorthQueryNoTemporalDueField,
    WorthQueryObservedApplicationRelation, WorthQueryObservedOutputAvailability,
    WorthQueryObservedResultSet, WorthQueryObservedSource, WorthQueryOperationAuthorizationDenial,
    WorthQueryOperationAuthorizationDenialIdentity, WorthQueryOperationAuthorizationDenialKind,
    WorthQueryOperationAuthorizationRefusalKind, WorthQueryOperationBodyAssessmentDenial,
    WorthQueryOperationBodyDecision, WorthQueryOperationBodyDenial,
    WorthQueryOperationBodyRequirementFinding, WorthQueryOperationBodyRequirementStatus,
    WorthQueryOperationBodyRequirementTarget, WorthQueryOperationProjectionDenial,
    WorthQueryOperationProjectionDenialKind, WorthQueryOperationScopeBinding,
    WorthQueryOperationScopeEntityBinding, WorthQueryOracleHistoryPageForTest,
    WorthQueryOracleOccurrenceForTest, WorthQueryOracleSignalMovementForTest,
    WorthQueryOrderedProgramAdoptionCoverage, WorthQueryOrdinaryApplicationRead,
    WorthQueryOrdinaryReadBatch, WorthQueryOrdinaryReadMetadata, WorthQueryOrdinaryReadProjection,
    WorthQueryOrdinaryReadVersion, WorthQueryOriginalOutputDemand,
    WorthQueryOutputAvailabilityDenial, WorthQueryOutputAvailabilityState,
    WorthQueryOutputDemandAdvance, WorthQueryOutputDemandDenial, WorthQueryOutputDemandDenialKind,
    WorthQueryOutputDemandNotifications, WorthQueryOutputDemandRecoveryPosture,
    WorthQueryOutputDemandSettlement, WorthQueryOutputReadCleanup, WorthQueryOutputReadCloseDenial,
    WorthQueryOutputReadinessDeliveryEvidence, WorthQueryOutputSettlementPosture,
    WorthQueryOutputSettlementProvenanceDenial, WorthQueryOutputSourceEvidence,
    WorthQueryOutputSourceReplay, WorthQueryOwnedRelationRefusal,
    WorthQueryPendingSourceExpectation, WorthQueryPerformedBranchAdoption,
    WorthQueryPerformedConditionalDefinitionPublication, WorthQueryPreparedBranchAdoption,
    WorthQueryPreparedBranchSetAdoption, WorthQueryPreparedEntitySelection,
    WorthQueryPreparedProgramMigration, WorthQueryPreparedRequiredOutputSource,
    WorthQueryPrerequisiteSelection, WorthQueryPrimaryGraph,
    WorthQueryPrimaryGraphApplicationReadinessSnapshot, WorthQueryPrimaryGraphApplicationRuntime,
    WorthQueryPrimaryGraphBootstrap, WorthQueryPrimaryGraphInstallationDenial,
    WorthQueryPrimaryGraphInstallationDenialKind, WorthQueryPrimaryGraphPublication,
    WorthQueryPrimaryMutationWorkEvidence, WorthQueryPrincipalResolutionDenial,
    WorthQueryPrincipalResolutionDenialKind, WorthQueryPrincipalResolutionMode,
    WorthQueryPrincipalResolutionRefusalKind, WorthQueryPriorOutputFamilyMember,
    WorthQueryProducerDenialDecodeDenial, WorthQueryProducerDenialEncodingRefusal,
    WorthQueryProducerDenialValue, WorthQueryProgramAdoptionAuthorizationDenial,
    WorthQueryProgramAdoptionCoverage, WorthQueryProgramAdoptionCoverageDenial,
    WorthQueryProgramCustodyDisposition, WorthQueryProgramCustodyDispositionInventory,
    WorthQueryProgramCustodyDispositionKind, WorthQueryProgramMigrationDescription,
    WorthQueryProgramMigrationPreparationDenial, WorthQueryProjectedApplicationMutation,
    WorthQueryPublicTemporalOperationAuthorization, WorthQueryPublicTemporalQueryAuthorization,
    WorthQueryPublicationFaultGuardForTest, WorthQueryPublicationFaultRegistrationDenial,
    WorthQueryReconstructedOutputEntity, WorthQueryRecordReservationObservationDenial,
    WorthQueryRecordedProducerDenialEncodingRefusal, WorthQueryRecordedProducerDenialValue,
    WorthQueryRecoveredAftermathCausality, WorthQueryRecoveredApplicationCommitReceipt,
    WorthQueryRecoveredDispatchOutbox, WorthQueryRecoveredProducerPublication,
    WorthQueryReleasedApplicationEffect, WorthQueryRequestedElevation,
    WorthQueryRequiredOutputConnectionDenial, WorthQueryRequiredOutputSourcePreparationFailure,
    WorthQueryRestoredGeneratedOutput, WorthQueryRetainedBatchQueryAdmissionDenial,
    WorthQueryRetainedGeneratedOutputEntity, WorthQueryRetainedSnapshotRead,
    WorthQueryReviewedElevation, WorthQueryScopeFreshnessCheck, WorthQueryScopeFreshnessDiagnostic,
    WorthQuerySelectedApplicationProducer, WorthQuerySelectedCorrectionSource,
    WorthQuerySelectedProductOperation, WorthQuerySelectedProgramInspection,
    WorthQuerySelectedProgramInspectionDenial, WorthQuerySourceExpectationDenial,
    WorthQuerySourceExpectationDenialKind, WorthQueryStoppedBranchSetAdoption,
    WorthQueryStorageRetentionDenial, WorthQueryStorageRetentionProgress,
    WorthQueryStorageRetentionStop, WorthQuerySuspendedGeneratedOutput, WorthQueryTemporalDueField,
    WorthQueryTemporalDueFieldWriter, WorthQueryTemporalInvocationFailure,
    WorthQueryTemporalInvocationFailureKind, WorthQueryTemporalOccurrenceOutcome,
    WorthQueryTemporalOperationAuthorization, WorthQueryTemporalOperationExecution,
    WorthQueryTemporalOperationInvoker, WorthQueryTemporalPrincipalAdmission,
    WorthQueryTemporalPrincipalFailure, WorthQueryTemporalPrincipalFailureKind,
    WorthQueryTemporalPrincipalSource, WorthQueryTemporalQueryAuthorization,
    WorthQueryTemporalQueryAuthorizationDenial, WorthQueryTemporalReconstructionAccess,
    WorthQueryTouchedRecordIdentity, WorthQueryUnpublishedBranchAdoption,
    WorthQueryUnpublishedGeneratedOutputRestoration, WorthQueryValueDecodeDenial,
    WorthQueryWorkflowDefinitionDisposition, WorthQueryWorkflowDispositions,
    WorthQueryWorkflowInstanceDisposition,
};

pub use crate::domain_computation::application_aftermath::{
    compensate_recovery_handle, dispose_recovery_handle, expire_recovery_handle,
    inspect_recovery_handle, reconcile_recovery_handle, resolve_recovery_handle,
    safe_retry_recovery_handle, ExternalEffectCausalLink, ExternalEffectClassification,
    ExternalEffectCorrelationIdentity, ExternalEffectNoEffectCause, ExternalEffectPosture,
    ExternalEffectPostureIdentity, ExternalEffectPostureKind, ExternalEffectProvenNoEffect,
    ExternalRailTransportFault, WorthQueryAdmittedIdempotencyRead, WorthQueryAftermathCausalRole,
    WorthQueryAftermathDerivationFailure, WorthQueryCommittedAftermathCausality,
    WorthQueryCorrectionLineageBinding, WorthQueryCorrectionSourceCoordinates,
    WorthQueryCorrectionSourceMember, WorthQueryDispatchOutboxDurabilityPosture,
    WorthQueryDispatchOutboxRecord, WorthQueryExternalDispatchCausalRelation,
    WorthQueryExternalDispatchPosture, WorthQueryExternalDispatchPostureKind,
    WorthQueryExternalDispatchRequest, WorthQueryExternalEffectCausalLadder,
    WorthQueryExternalEffectDispatch, WorthQueryExternalEffectTransport,
    WorthQueryExternalTransportOutcome, WorthQueryInboundOccurrenceClaims,
    WorthQueryInboundOccurrenceVerifier, WorthQueryInboundVerificationDenial,
    WorthQueryOpaqueRecoveryWireIdentity, WorthQueryPerformedExternalRedispatch,
    WorthQueryRecordedCorrectionSource, WorthQueryRecoveryClaimStatus,
    WorthQueryRecoveryCompensateAdmission, WorthQueryRecoveryCurrentDecision,
    WorthQueryRecoveryDisclosureAdmission, WorthQueryRecoveryDisposalDenial,
    WorthQueryRecoveryDisposalReceipt, WorthQueryRecoveryDurabilityPosture,
    WorthQueryRecoveryEffectAuthority, WorthQueryRecoveryExpiryDecision,
    WorthQueryRecoveryExpiryEvaluation, WorthQueryRecoveryHandle, WorthQueryRecoveryHandleBinding,
    WorthQueryRecoveryHandleDenial, WorthQueryRecoveryHandleDenialKind,
    WorthQueryRecoveryInspectAuthority, WorthQueryRecoveryInspectionView,
    WorthQueryRecoveryReconcileAdmission, WorthQueryRecoverySafeRetryAdmission,
    WorthQueryRecoverySafeRetryDenial, WorthQueryRecoverySourceDenial,
    WorthQueryRecoveryTransitionDenial,
};
pub use crate::domain_computation::primary_graph::output_lineage::{
    WorthQueryPriorOutputDenial, WorthQueryPriorOutputDenialKind,
};
pub use crate::domain_computation::runtime_time::WorthQueryRuntimeTimeSample;
pub use worth_runtime_bridge::facade::RelationalBridgeRecordIdentityParts;
pub use worth_signal::facade::runtime::SignalConditionalEvaluationBudget;

pub use crate::domain_computation::{
    WorthQueryProviderSessionControlStopKind, WorthQueryProviderSessionDenialKind,
    WorthQueryProviderSessionGrant, WorthQueryProviderSessionGrantControlDenial,
    WorthQueryProviderSessionGrantControlForTest, WorthQueryProviderSessionReceiver,
};

pub use crate::domain_computation::execution_runtime::product_world::installed_source_reads_on_this_thread_for_test;
pub use crate::domain_computation::invalidation_equivalence_control::WorthQueryInvalidationEquivalenceForTest;
/// The Signal owner's typed safe-point refusal, exposed for request-custody probes.
pub use worth_signal::facade::SignalCheckpointDenial as SignalCheckpointDenialForTest;
pub use worth_signal::facade::{
    signal_request_charges_on_this_thread_for_test, signal_request_refusals_on_this_thread_for_test,
};
/// Passive execution, World and Signal observations grant no request or publication authority.
pub use {
    worth_query_execution_lineage::facade::domain_computation::execution_observation::WorthQueryExecutionObservation,
    worth_runtime_world::facade::RuntimeWorldReadObservation,
    worth_signal::facade::SignalRequestWorkObservation,
};

pub use crate::domain_computation::primary_graph::{
    WorthQueryManagedPhaseStorageForTest, WorthQueryOutputDiscoveryRecipe,
};
/// Native delivery causes carried by the Query host audience.
pub use worth_runtime_bridge::facade::{
    BridgeConditionalDenialKind, BridgeCorrespondenceDeliveryStop,
    BridgeExecutionBasisFinalizationFailureKind,
};

/// Original field refusals carried through primary-graph installation.
pub use crate::domain_computation::application_aftermath::dispatch_journal::{
    QueryDispatchCustody, QueryDispatchRecordedObservation, QueryDispatchUnresolvedCause,
};
pub use crate::domain_computation::primary_graph::application_contribution::producer::synchronous_outputs::{
    SynchronousCaptureRetentionCountsForTest, SynchronousCaptureRetentionForTest,
    SynchronousOutputEdges,
};
pub use crate::domain_computation::primary_graph::application_contribution::synchronous_outputs::SynchronousDiscoveredOutputRoot;

pub use crate::domain_computation::application_aftermath::correction_material::QueryCorrectionMaterialDenial;
pub use crate::domain_computation::primary_graph::conditional_operation::WorthQueryTemporalOccurrenceSchedule;
pub use crate::domain_computation::primary_graph::provider::aftermath_causality::readmission::QueryHomeCorrectionLineageDenial;
pub use crate::domain_computation::primary_graph::WorthQueryCorrectionRetentionDenial;
pub use crate::domain_computation::primary_graph::{
    WorthQueryCapabilityCalendar, WorthQueryCapabilityCalendarDenial, WorthQueryRuntimeClock,
    WorthQueryRuntimeTimeDenial,
};
pub use worth_runtime_bridge::facade::{
    BackpressurePosture, BridgeLiveResumeBasis, BridgeLiveSubscriptionOptions,
    BridgeLiveSubscriptionWake, BridgeManagedSignalSubscription,
    BridgeManagedSignalSubscriptionDenial, BridgeManagedSignalSubscriptionOptions,
    DeliveryCoalescing,
};
pub use worth_signal::facade::ObservationPolicy;
