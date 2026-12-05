pub(crate) mod authored_section;
mod authoritative_delivery;
mod authoritative_delivery_view;
pub use authored_section::{
    BridgeAuthoredBranchDenial, BridgeAuthoredBranchRetirementDenial, BridgeAuthoredBranchView,
    BridgeAuthoredDependencyDescription, BridgeAuthoredInstallationBindings,
    BridgeAuthoredReadmissionDenial, BridgeAuthoredSection, BridgeAuthoredSectionDenial,
    BridgeDurableDefinitionCompletion, BridgeDurableDefinitionCompletionDenial,
    BridgeDurableDefinitionPublicationDenial, BridgeDurableForkPublicationDenial,
    BridgePlannedDefinitionLeg, BridgePlannedProgrammeLeg, BridgePlannedSignalLeg,
    BridgePreparedAuthoredDefinitionPublication, BridgePreparedAuthoredSignalLeg,
    BridgePreparedProgrammePublication, BridgeReadmittedAuthoredAssembly,
    BRIDGE_AUTHORED_SECTION_PROTOCOL, BRIDGE_AUTHORED_SECTION_VERSION,
    BRIDGE_PLANNED_DEFINITION_LEG_VERSION,
};
mod authored_declaration;
mod authored_provider;
mod authored_provider_builders;
mod authored_provider_retention;
pub use authored_provider::{
    BridgeAuthoredConditionalProvider, BridgeAuthoredProviderDenial,
    BridgeAuthoredProviderDescription, BridgeAuthoredProviderDescriptions,
};
mod authored_execution;
mod authored_home_retirement;
mod authored_inspection;
pub use authored_home_retirement::RetiringBridgeAuthoredAssembly;
mod causal_observation;
mod compatibility;
mod contract;
mod decision_evidence;
mod declared_signal_node;
mod denial;
mod evaluation_reuse;
mod evaluation_session;
mod execution;
mod execution_view;
pub use execution_view::{observe_conditional_views_for_test, BridgeConditionalExecutionView};
mod installation_admission;
mod installation_extension;
mod installed_lowering;
mod lifecycle_probe;
mod liveness;
pub use authored_declaration::BridgeAuthoredConditionalDeclaration;
pub use authored_execution::BridgeAuthoredConditionalExecution;
mod lowering;
mod lowering_authority;
mod lowering_identity;
mod lowering_installation;
mod lowering_registry;
mod managed_time;
mod memory_execution;
mod memory_managed_time;
#[cfg(test)]
pub(crate) use managed_time::budget_tests::assert_retention_boundaries;
#[cfg(test)]
pub(crate) use managed_time::quarantine_tests::assert_lane_quarantine;
#[cfg(test)]
#[path = "conditional_execution/retention/context_tests.rs"]
mod context_retention_tests;
mod managed_wake_execution;
mod observation_retention;
mod output_comparison;
mod owned_async;
mod owned_async_observation;
mod owned_installation;
mod owned_retirement;
mod owned_target_index;
mod provider_admission;
mod provider_semantics;
mod providers;
mod reconstitution;
mod resolver_adapters;
mod retained_decision;
mod retention;
#[cfg(test)]
pub(crate) use context_retention_tests::{assert_context_retention, ContextRetentionCapture};
#[cfg(test)]
pub(crate) use retention::definition_candidate_oracle;
mod runtime_builder;
mod runtime_posture;
mod sealed_runtime_assembly;
mod semantic_contract;
mod semantic_observation_plan;
mod semantic_observations;
mod service_binding;
mod signal_basis_binding;
mod signal_port;
mod source_projection;
mod successor_reconstitution;

pub use causal_observation::BridgeConditionalCausalObservation;
pub use compatibility::{
    BridgeConditionalComparisonWork, BridgeConditionalContinuityDenial,
    BridgeConditionalContinuityMismatch, BridgeConditionalExecutionAffinity,
    BridgeConditionalExecutionAffinityDenial, BridgeConditionalExecutionAffinityMismatch,
    BridgeConditionalLoweringAdmissionError, BridgeConditionalLoweringContinuity,
    BridgeConditionalLoweringRetention, BridgeConditionalProviderRole,
    BridgeLiveConditionalLowering,
};
pub use contract::{BridgeConditionalInstallationRequest, BridgeOwnedSignalRuntime};
pub use decision_evidence::BridgeConditionalDecisionEvidence;
pub use denial::{BridgeConditionalDenial, BridgeConditionalDenialKind};
pub use evaluation_reuse::{
    BridgeConditionalEvaluationReadmissionCounters, BridgeConditionalEvaluationReadmissionRequest,
};
pub use evaluation_session::{
    BridgeConditionalEvaluationAdmissionRequest, BridgeConditionalEvaluationSession,
    BridgeConditionalEvaluationSource,
};
pub use execution::{
    BridgeConditionalExecutionCounters, BridgeConditionalExecutionRequest,
    BridgeConditionalQueryContinuationAdmission, BridgeConditionalReentryCounters,
};
pub use installation_extension::{
    BridgeAppliedConditionalInstallationExtension, BridgePreparedConditionalInstallationExtension,
};
pub use installed_lowering::{
    BridgeInstalledConditionalLowering, BridgeInstalledConditionalLoweringCounters,
};
pub use lifecycle_probe::BridgeConditionalRuntimeLifecycleProbe;
pub use lowering_authority::{
    BridgeConditionalLoweringIdentityKind, BridgeConditionalLoweringProjectionIdentity,
};
pub use managed_time::{
    BridgeManagedClockAcceptedObservation, BridgeManagedClockBinding, BridgeManagedClockClosure,
    BridgeManagedClockInstallationParts, BridgeManagedClockObservationOutcome,
    BridgeManagedClockObservationParts, BridgeManagedClockWake, BridgeManagedDueWake,
    BridgeManagedDueWakeBatch, BridgeManagedDueWakeBuffer, BridgeManagedDueWakeIntoIter,
    BridgeManagedSignalSubscription, BridgeManagedSignalSubscriptionDenial,
    BridgeManagedSignalSubscriptionOptions, BridgeManagedTemporalDenial,
    BridgeManagedTemporalDenialKind, BridgeManagedTemporalIntentIdentity,
    BridgeManagedTemporalIntentLifecycle, BridgeManagedTemporalIntentReconciliation,
    BridgeManagedTemporalIntentReconciliationParts, BridgeTemporalCondition,
    BridgeTemporalEventResetReport,
};
pub use managed_wake_execution::{
    BridgeManagedConditionalComputeInput, BridgeManagedConditionalExecutionRequest,
};
pub use output_comparison::{
    BridgeExactOutputComparison, BridgeOutputComparisonDenial, BridgeOutputComparisonStage,
};
pub use owned_async::{
    BridgeOwnedAsyncCommittedCompletion, BridgeOwnedAsyncComputationKey,
    BridgeOwnedAsyncDeclarationDescription, BridgeOwnedAsyncManagedDenial,
    BridgeOwnedAsyncManagedRequestAdmission, BridgeOwnedAsyncManagedRevalidation,
    BridgeOwnedAsyncReleasedResource, BridgeOwnedAsyncRequestResponseDeclaration,
    BridgeOwnedAsyncResourcePolicies, BridgeOwnedAsyncResourceReleaseRefusal,
    BridgeOwnedAsyncResourceStep, BridgeOwnedAsyncRetention, BridgeOwnedAsyncRetryProgress,
};
pub use owned_async_observation::{
    BridgeAsyncEffectsIndeterminateObservation, BridgeOwnedAsyncCompletionAdmission,
    BridgeOwnedAsyncEffectsIndeterminateIssuer, BridgeOwnedAsyncRequestAdmission,
    BridgeOwnedAsyncRetryAdmission, BridgeOwnedAsyncRetrySchedule,
    BridgeOwnedAsyncRevalidationAdmission, BridgeOwnedAsyncSupersessionAdmission,
    BridgeOwnedAsyncTimeoutAdmission,
};
pub use owned_installation::BridgeOwnedConditionalInstallationRequest;
pub use provider_semantics::{
    BridgeConditionalProviderHeapRetention, BridgeConditionalProviderRetentionOverflow,
    BridgeConditionalProviderSemantics,
};
pub use providers::{
    BridgeConditionalComparatorProvider, BridgeConditionalComputeProvider,
    BridgeConditionalConditionProvider, BridgeConditionalProviderSet,
    BridgeConditionalResolverContext, BridgeConditionalSemanticObservation,
    BridgeConditionalTriggerProvider, BridgeConditionalWakeProvider,
};
pub use reconstitution::BridgeConditionalRuntimeReconstitutionReport;
pub use retained_decision::{
    BridgeConditionalDecisionReentryRequest, BridgeRetainedConditionalDecisionSeed,
};
pub use retention::BridgeConditionalRetentionObservation;
pub use runtime_builder::BridgeAuthoredPreservationDenial;
pub use runtime_builder::{
    BridgeAuthoredProgrammeHandoffDenial, BridgePreparedAuthoredProgrammeHandoff,
};
pub use runtime_builder::{BridgeConditionalRuntimeBuilder, BridgeFreshAuthoredBindings};
pub use runtime_builder::{
    BridgeInitialSourceDenial, BridgeInitialSourcePreparationRefusal,
    BridgeInitialSourcePublication, BridgePublishedInitialSource,
};
pub use sealed_runtime_assembly::BridgeSealedRuntimeAssembly;
pub use semantic_contract::{
    BridgeConditionalCondition, BridgeConditionalContract, BridgeConditionalContractParts,
    BridgeConditionalLocation,
};
pub use signal_basis_binding::BridgeConditionalSignalBasisBinding;

pub use successor_reconstitution::BridgePreparedConditionalReconstitution;

mod signal_denial;
mod signal_execution_denial;
pub use signal_denial::BridgeSignalDenial;
#[cfg(test)]
#[path = "conditional_execution_inline_type_budget.rs"]
pub(crate) mod inline_type_budget;
mod signal_service_denial;
