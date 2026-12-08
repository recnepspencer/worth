//! Public contract for the internal execution authority.

pub use crate::{__worth_query_complete_feature, worth_query_application_program};
#[doc(hidden)]
pub use worth_query_declaration::facade as declaration;
#[doc(hidden)]
#[doc(hidden)]
pub use worth_query_declaration::worth_query_feature_spec;

/// Canonical diagnostic evidence protocol shared by the internal Query engine.
/// These identities describe evidence; they grant no execution or inspection authority.
#[doc(hidden)]
pub mod evidence_identity {
    pub use crate::domain_computation::evidence_identity::{
        canonical_hash_parts, digest_hash_parts, worth_query_evidence_identity,
        WorthQueryAuthorityLane, WorthQueryEvidenceIdentity,
        WorthQueryEvidenceIdentityComparisonError, WorthQueryEvidenceIdentityDerivationDenial,
        WorthQueryEvidenceIdentityEncoder, WorthQueryEvidenceIdentityKey,
        WorthQueryEvidenceIdentityScheme, WorthQueryEvidenceScope, WorthQueryEvidenceTag,
        WorthQueryReadExecutionEngine,
    };
}

/// Operational causal inspection owner; application entry still requires native receipts.
#[doc(hidden)]
pub mod causal_inspection;

/// Fresh application inspection; only its supported result and request vocabulary.
pub mod application_inspection {
    pub use crate::domain_computation::primary_graph::causal_inspection::{
        CausalInspectionReason, CausalObservationMissingReferencePosture,
        DiagnosticComparisonDenial, FactlessCurrentness, OutputFieldCaptureFailure,
        OwnEffectOnReads, RebaseVerificationReason, WorthQueryApplicationDisclosureContractDenial,
        WorthQueryApplicationEvidenceFamily, WorthQueryApplicationFactKey,
        WorthQueryApplicationInspectionCanonicalRefusal, WorthQueryApplicationInspectionDenial,
        WorthQueryApplicationInspectionOwnerRefusal, WorthQueryApplicationInspectionRequest,
        WorthQueryApplicationInspectionResourceRefusal, WorthQueryApplicationInspectionStage,
        WorthQueryApplicationInspectionStopKind, WorthQueryApplicationMaterializationPolicy,
        WorthQueryApplicationMaterializationRequest, WorthQueryApplicationProducerConnection,
        WorthQueryApplicationProducerEvaluation, WorthQueryApplicationQueryGovernanceDenialKind,
        WorthQueryApplicationQueryInstallationDenial,
        WorthQueryApplicationQueryInstallationDenialKind, WorthQueryApplicationQueryObservation,
        WorthQueryApplicationRichMaterialization, WorthQueryChangedInspectionRequest,
        WorthQueryChangedReferenceOnlyInspectionRequest, WorthQueryComparedApplicationInspection,
        WorthQueryConditionalHistoryAvailability, WorthQueryConditionalHistoryDecisionClass,
        WorthQueryConditionalHistoryOutcome, WorthQueryConnectedApplicationInspection,
        WorthQueryConnectedInspectionRequest, WorthQueryConnectedReferenceOnlyInspectionRequest,
        WorthQueryEvaluatedApplicationInspection, WorthQueryEvaluatedInspectionRequest,
        WorthQueryEvaluatedReferenceOnlyInspectionRequest, WorthQueryHistoricalProducerRead,
        WorthQueryInspectionEvidenceAvailability, WorthQueryInspectionReadTerminalDenial,
        WorthQueryInspectionRetainedEvidence, WorthQueryInspectionSupplierEvidence,
        WorthQueryManagedGraphReadDenial, WorthQueryManagedGraphWorkSessionStartDenial,
        WorthQueryMaterializedApplicationInspection, WorthQueryMaterializedConditionalHistory,
        WorthQueryMaterializedConnectedInspectionRequest, WorthQueryMaterializedEvidenceReference,
        WorthQueryMaterializedFamilyOutcome, WorthQueryMaterializedFieldValue,
        WorthQueryMaterializedInspectionRequest, WorthQueryMaterializedPerformedSourceInspection,
        WorthQueryMaterializedQueryField, WorthQueryMaterializedQueryProjection,
        WorthQueryMaterializedQueryRelation, WorthQueryMaterializedQueryRow,
        WorthQueryMaterializedSourceEffects, WorthQueryMaterializedSourceField,
        WorthQueryMaterializedSourceFieldEffect, WorthQueryMaterializedSourceInspectionRequest,
        WorthQueryObservedApplicationInspection, WorthQueryObservedInspectionRequest,
        WorthQueryPerformedSourceInspection, WorthQueryPerformedSourceInspectionRequest,
        WorthQueryProducerConnectionDenial, WorthQueryProducerEvaluationDecision,
        WorthQueryProducerEvaluationDenial, WorthQueryProducerEvaluationIneligibility,
        WorthQueryProducerOutputConnectionDenial, WorthQueryProjectionMaterializationRefusal,
        WorthQueryReferenceOnlyInspectionRequest, WorthQuerySourceInspectionRequest,
        WorthQuerySourceReferenceOnlyInspectionRequest,
    };
    pub use worth_query_execution_contracts::facade::IndexedSelectionReobserveDenial;
    pub use worth_query_execution_runtime::facade::StoreDenial;
    pub use worth_runtime_bridge::facade::{
        BridgeConditionalLoweringProjectionIdentity, BridgeConditionalSemanticObservation,
    };
    pub use worth_signal::facade::adapters::SignalInvalidationCausalObservation;
}

pub mod domain_computation;

/// The execution runtime: product world and branch setup, performed-change
/// delivery, direct and workflow runs with their cleanup, and Runtime World
/// budgets and cancellation.
pub mod runtime {
    pub use worth_execution::time;
    pub use worth_foundational::time::{BootEpoch, ClockSourceIdentity, TimeUnavailable};

    pub use crate::domain_computation::execution_runtime::product_world::{
        WorthQueryPerformedRelationalProductChange,
        WorthQueryPerformedRelationalProductChangeDeliveryDenial,
        WorthQueryPerformedRelationalProductChangeDeliveryDenialKind,
        WorthQueryPerformedRelationalProductChangeDeliveryOutcome,
        WorthQueryProductBranchCreationDenial, WorthQueryProductWorldResources,
    };
    pub use crate::domain_computation::execution_runtime::{
        WorthQueryApplicationQueryResourceProfile, WorthQueryBranchCoordinationResourceProfile,
        WorthQueryExecutionInstallationAuthority, WorthQueryExecutionInstallationCommitDenial,
        WorthQueryExecutionRuntime, WorthQueryExecutionRuntimeInstallation,
        WorthQueryExecutionRuntimeInstaller, WorthQueryInvalidationResources,
        WorthQueryOutputDemandLimits, WorthQueryOutputDemandResourceProfile,
        WorthQueryRuntimeAuthorityIdentity,
    };
    pub use crate::domain_computation::{
        WorthQueryAdmittedDirectRun, WorthQueryAdmittedWorkflowRun,
        WorthQueryDirectGraphStepOutcome, WorthQueryDirectRunCleanupFailure,
        WorthQueryDirectRunCleanupReceipt, WorthQueryDirectRunTerminal,
        WorthQueryExecutionBoundOperationAuthority, WorthQueryExecutionOperationBindingDenial,
        WorthQueryInstalledDomainExecutionAuthority, WorthQueryManagedDirectRunAdmissionFailure,
        WorthQueryManagedGraphCallRequest, WorthQueryManagedRunAdmission,
        WorthQueryManagedTruthReadRequest, WorthQueryManagedWorkflowRunAdmissionFailure,
        WorthQueryRunningDirectRun, WorthQueryRunningWorkflow, WorthQueryWorkflowGraphStepOutcome,
        WorthQueryWorkflowRunCleanupOutcome, WorthQueryWorkflowRunCleanupReceipt,
        WorthQueryWorkflowRunTerminal,
    };
    pub use worth_execution::{
        build_ordered_tree, build_sorted_ordered_tree, insert_ordered_tree, remove_ordered_tree,
        CancellationSource, CancellationToken, ConstructionDenial, ExecutionAllocationDenial,
        ExecutionAllocationDenialClass, ExecutionAllocationPolicy, ExecutionAuthority,
        ExecutionAuthorityConfig, ExecutionMemoryReservation, ExecutionOrderedMapDenial,
        ExecutionOrderedTreeBounds, ExecutionOrderedTreeNode, ExecutionOrderedTreeStorage,
        ExecutionPhysicalAllocationDenialKind, ExecutionRequestArrayDenial, ExecutionResourceLease,
        LeaseDenial, LeaseRequest, MapKernelStop, MemoryLimitDenial, MemoryLimitLevel,
        WorkCeilingDenial,
    };
    pub use worth_foundational::{
        DeterminismContract, ExecutionBudget, ExecutionPosture, ExecutionRequestPolicy,
    };
    pub use worth_runtime_world::facade::{
        CompositeComponentChangePosture, CompositeSignalPublicationIdentity, NoEffectCause,
        ProductUnpublishedCause, RuntimeWorldBranchAdmissionDenial,
        RuntimeWorldBranchBudgetInstallation, RuntimeWorldBudgetDenial,
        RuntimeWorldBudgetInstallation, RuntimeWorldBudgets, RuntimeWorldCancellationSource,
        RuntimeWorldCancellationToken, RuntimeWorldCustodyBudgetInstallation,
        RuntimeWorldHistoryBudgetInstallation, RuntimeWorldObservationBudgetInstallation,
        RuntimeWorldPublicationBudgetInstallation, RuntimeWorldRecoveryBudgetInstallation,
        RuntimeWorldRetentionBudgetInstallation, RuntimeWorldServiceDenial,
    };
    pub use worth_signal::facade::branch::{
        validate_signal_branch_name, ValidatedSignalBranchName,
    };
}

/// Read-only owner observations for cert-band consumers.
pub mod certification {
    pub use crate::domain_computation::primary_graph::product_operation::branch_merge::archive_replay::{
        replay_review_archive, ReplayedReviewArchive, ReviewArchiveReplayDenial,
    };
    pub use crate::domain_computation::primary_graph::application_query::managed_index::certification::{
        measure_certification_request, WorthQueryCertificationManagedIndexPages,
        WorthQueryCertificationManagedIndexPagesDenial,
    };
    pub use crate::domain_computation::primary_graph::application_runtime::certification_managed_index::WorthQueryCertificationManagedIndexRuntimeExt;
    pub use crate::domain_computation::primary_graph::{
        WorthQueryCertificationApplicationWork, WorthQueryCertificationCostObservation,
        WorthQueryCertificationCostRuntimeExt, WorthQueryCertificationCostScope,
        WorthQueryCertificationWorldHistory, WorthQueryCertificationWorldRetention,
    };
}

pub mod application_contribution;
pub mod application_discovery;
pub mod application_installation;
pub mod application_invariants;
pub mod branch_merge;
pub mod domain_refusal;
pub mod eligibility;
pub mod observed {
    pub use worth_query_execution_lineage::facade::primary_graph::ordinary_read::observed::{
        ObservedReadingChannel, ObservedReadingDenial,
    };
    pub use worth_query_execution_query::facade::primary_graph::application_runtime::observed::{
        ObservedDenial, WorthQueryObservedCall, WorthQueryObservedOutcome,
    };
    pub use worth_query_execution_runtime::facade::execution_runtime::product_world::{
        ObservedIngestReceipt, WorthQueryObservedSignalWatch,
    };
}
pub mod product;

pub mod provider_session;

pub mod graph_inspection;
pub use worth_query_execution_query::facade::ordered_index;
pub mod primary_graph;

/// Convergence epochs: bounded iteration of a run toward a stable result, with
/// domain providers that compare, measure progress, and detect repeated
/// states, plus terminal reports.
pub mod convergence_epoch;

/// The installed-runtime surface in one place: `runtime`, `domain_computation`,
/// `provider_session`, and `convergence_epoch`.
pub mod installed {
    pub use super::{convergence_epoch, domain_computation, provider_session, runtime};
}

#[doc(hidden)]
pub mod integration {
    pub use crate::domain_computation::execution_runtime::product_world::{
        WorthQueryProductRelationalInstallation, WorthQueryProductRuntime,
        WorthQueryProductRuntimeInstallationDenial, WorthQueryProductSharedRoot,
        WorthQueryProductWorldResources, WorthQueryRelationalSourceInstallationDenial,
        WorthQueryRelationalSourceOwner,
    };
    pub use crate::domain_computation::execution_runtime::WorthQueryInvalidationResources;
    pub use worth_execution::{ExecutionAuthority, ExecutionAuthorityConfig};
    pub use worth_foundational::{
        DeterminismContract, ExecutionBudget, ExecutionPosture, ExecutionRequestPolicy,
    };
    use worth_query_installation::facade::{
        ApplicationSchema, WorthQueryInstalledApplicationSchema,
    };
    use worth_relational::facade::runtime::RelationalRuntime;
    pub use worth_runtime_world::facade::{
        RuntimeWorldBranchBudgetInstallation, RuntimeWorldBudgetDenial,
        RuntimeWorldBudgetInstallation, RuntimeWorldBudgets, RuntimeWorldCustodyBudgetInstallation,
        RuntimeWorldHistoryBudgetInstallation, RuntimeWorldObservationBudgetInstallation,
        RuntimeWorldOwnedAsyncRequestAdmissionDenial, RuntimeWorldPublicationBudgetInstallation,
        RuntimeWorldRecoveryBudgetInstallation, RuntimeWorldRetentionBudgetInstallation,
    };

    use crate::domain_computation::execution_runtime::{
        WorthQueryExecutionInstallationAuthority, WorthQueryExecutionRuntime,
    };
    use crate::domain_computation::primary_graph::{
        WorthQueryPrimaryGraphBootstrap, WorthQueryPrimaryGraphInstallationDenial,
        WorthQueryPrimaryGraphPublication,
    };

    pub use crate::domain_computation::artifact_owner::{
        WorthQueryArtifactAccessAuthority, WorthQueryArtifactProductionAuthority,
        WorthQueryArtifactTransferAdmission, WorthQueryWorkflowArtifactAuthority,
        WorthQueryWorkflowArtifactRegistry,
    };
    pub use crate::domain_computation::provider_session::graph_provider::bounded_step::provider_anchor::WorthQueryGraphProviderAnchor;
    pub use crate::domain_computation::primary_graph::WorthQueryPrimaryGraphIntegrationHandle;
    pub use crate::domain_computation::primary_graph::{
        WorthQueryPrimaryGraphIndexRefreshDenial,
        WorthQueryPrimaryGraphIndexRefreshDenialKind,
        WorthQueryApplicationInvariantFactories,
        WorthQueryApplicationInvariantSchemaResolver,
    };

    pub fn prepare_primary_graph_with_relational_runtime<Schema>(
        phase: &crate::domain_computation::primary_graph::WorthQueryBootstrapAdvancementPhase<'_>,
        authority: &WorthQueryExecutionInstallationAuthority,
        runtime: &WorthQueryExecutionRuntime,
        installed_schema: &WorthQueryInstalledApplicationSchema<Schema>,
        relational_runtime: RelationalRuntime,
        product_world_resources: WorthQueryProductWorldResources,
    ) -> Result<WorthQueryPrimaryGraphBootstrap<Schema>, WorthQueryPrimaryGraphInstallationDenial>
    where
        Schema: ApplicationSchema,
    {
        authority.prepare_primary_graph_with_relational_runtime(
            phase,
            runtime,
            installed_schema,
            relational_runtime,
            product_world_resources,
        )
    }

    pub fn prepare_primary_graph_with_relational_runtime_and_invariants<Schema>(
        phase: &crate::domain_computation::primary_graph::WorthQueryBootstrapAdvancementPhase<'_>,
        authority: &WorthQueryExecutionInstallationAuthority,
        runtime: &WorthQueryExecutionRuntime,
        installed_schema: &WorthQueryInstalledApplicationSchema<Schema>,
        relational_runtime: RelationalRuntime,
        product_world_resources: WorthQueryProductWorldResources,
        invariant_factories: WorthQueryApplicationInvariantFactories<Schema>,
    ) -> Result<WorthQueryPrimaryGraphBootstrap<Schema>, WorthQueryPrimaryGraphInstallationDenial>
    where
        Schema: ApplicationSchema,
    {
        authority.prepare_primary_graph_with_relational_runtime_and_invariants(
            phase,
            runtime,
            installed_schema,
            relational_runtime,
            product_world_resources,
            invariant_factories,
        )
    }
    #[doc(hidden)]
    pub fn product_world_resources_for_test(
        retained_composite_commits: u64,
        clock: worth_query_admission::facade::authenticated_principal::WorthQueryAdmissionClock,
    ) -> WorthQueryProductWorldResources {
        crate::domain_computation::execution_runtime::product_world::test_product_world_resources_with_history_limit_for_test(
            retained_composite_commits,
            clock,
        )
    }
    #[doc(hidden)]
    pub fn prepare_primary_graph_with_active_snapshot_limit_for_test<Schema>(
        phase: &crate::domain_computation::primary_graph::WorthQueryBootstrapAdvancementPhase<'_>,
        authority: &WorthQueryExecutionInstallationAuthority,
        runtime: &WorthQueryExecutionRuntime,
        installed_schema: &WorthQueryInstalledApplicationSchema<Schema>,
        maximum_active_snapshots: usize,
        product_world_resources: WorthQueryProductWorldResources,
    ) -> Result<WorthQueryPrimaryGraphBootstrap<Schema>, WorthQueryPrimaryGraphInstallationDenial>
    where
        Schema: ApplicationSchema,
    {
        let relational = worth_relational::facade::runtime::RelationalRuntimeApi::builder()
            .profile(worth_relational::facade::config::RelationalRuntimeProfile::AiWorkflow)
            .publication(worth_relational::facade::config::PublicationConfig {
                coherent_publication_required: true,
                max_patch_records_per_commit: None,
                max_published_snapshot_handles: Some(256),
                max_active_snapshot_handles: Some(maximum_active_snapshots),
                max_transaction_savepoints: 4_096,
                max_prepared_candidates: Some(1_024),
            })
            .build()?;
        prepare_primary_graph_with_relational_runtime(
            phase,
            authority,
            runtime,
            installed_schema,
            relational,
            product_world_resources,
        )
    }

    pub fn retain_primary_graph_integration_handle(
        runtime: &WorthQueryExecutionRuntime,
    ) -> Option<WorthQueryPrimaryGraphIntegrationHandle> {
        use worth_query_execution_query::facade::ports::QueryExecutionRuntimeInternalPort as _;
        runtime.retain_primary_graph_integration_handle()
    }

    pub fn publish_primary_graph<Schema>(
        phase: &crate::domain_computation::primary_graph::WorthQueryBootstrapAdvancementPhase<'_>,
        bootstrap: WorthQueryPrimaryGraphBootstrap<Schema>,
        runtime: &mut WorthQueryExecutionRuntime,
        authority: &WorthQueryExecutionInstallationAuthority,
    ) -> Result<WorthQueryPrimaryGraphPublication, WorthQueryPrimaryGraphInstallationDenial>
    where
        Schema: ApplicationSchema,
    {
        bootstrap.publish(phase, runtime, authority)
    }

    #[doc(hidden)]
    pub fn classify_conditional_signal_for_certification(
        evidence: &worth_runtime_bridge::facade::BridgeConditionalDecisionEvidence,
    ) -> worth_query_execution_contracts::facade::WorthQueryConditionalSignalDecision {
        crate::domain_computation::primary_graph::classify_bridge_signal(evidence)
    }
}

pub use crate::domain_computation::primary_graph::application_query::WorthQueryDerivedPairReadPlans;
pub use worth_execution::ExecutionRequest;

/// Mechanically closed Host Home composition; applications use Query Host.
#[doc(hidden)]
pub mod application_home_integration;
pub mod correction_material;
pub mod query_obligations;

/// Thin forwarding surface for execution-time persistent naming lowering,
/// birth-plan assembly, commit wiring, and admitted name elevation.
pub mod application_naming {
    pub use crate::domain_computation::primary_graph::{
        BeforeNameResolution, NameOwnerOf, PersistentNameReadVeto,
        WorthQueryDecisionGroupResolution, WorthQueryDecisionNameDenial,
        WorthQueryDecisionNameResolution,
    };
    pub use worth_query_execution_naming::facade::{
        admit_output_birth, admit_same_commit_names, candidate_entity_birth_of,
        candidate_entity_name_of, candidate_relation_birth_of, candidate_relation_name_of,
        invariant_entity_birth_of, invariant_entity_name_of, same_commit_name_of,
        AdmittedCommitNames, AuthoredOperationNaming, BoundOperationNaming, CandidateBirth,
        CommittedNamedTransaction, DiscriminatorBasisDenialReason, ExecutionNameBirthPlan,
        ExecutionNameBirthPlanBuilder, ExecutionNameReadDenial, ExecutionNameReader,
        ExecutionNameResolveDenial, ExecutionNamedMergeKeeper, ExecutionNamingCommitAuthority,
        ExecutionNamingDenial, ExecutionPendingEntityBirth, ExecutionPendingRelationBirth,
        ExecutionSplitChildSpec, InvariantNameRead, LineageNameDenial, LineagePostureKind,
        LineageRecordTarget, LoweredExecutionGroupScheme, LoweredExecutionNameSchemeCatalog,
        NameReadCurrentness, NameReadDependencies, NameReadStaleness, NameResolutionCandidates,
        ObservedEntityNames, OperationMergeKeeper, OperationNamedOutput, OperationNamingEntry,
        OperationNamingProgram, OperationOutputKey, OutputBirthPosture, PersistentNameHolder,
        WorthQueryLeastMergeKeeper, WorthQueryOutputBirth, WorthQueryOutputMergeKeeper,
        WorthQueryOutputNameDenial,
    };
    pub use worth_relational::facade::aggregate_identity::AggregateGroupNamingDenial;
}
pub mod blobs {
    pub use worth_query_execution_attempt::facade::blobs::PendingBlobAttachment;
}
