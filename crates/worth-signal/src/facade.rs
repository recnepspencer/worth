//! Public API boundary for `worth-signal`.
//! External components should import through this module.
//!
//! The facade is an export map, not an implementation layer. Capability
//! modules below classify the stable public surface by audience and domain;
//! their behavior remains owned by the graph, runtime, diagnostics, and
//! integration modules that implement it.
//!
//! Core recipe, observation, async capability, and diagnostic types are
//! available directly from this facade:
//!
//! ```
//! use worth_signal::facade::{
//!     AsyncCapableNode, GraphMetrics, KeyedRecipe, KeyedRecipeInstance, NodeExplanation,
//!     ObservationHandle, ObservationListener, ObservationPolicy, OutputEquivalencePolicy,
//!     Recipe, RuntimeMetrics,
//! };
//! ```

mod async_node;
mod resource;

pub mod adapters;
pub mod branch;
pub mod core;
pub mod diagnostics;
pub mod durability;
pub mod history;
pub mod runtime;
pub mod schema;
pub mod specialist;

pub use crate::runtime_policy::{
    compile_signal_runtime_policy, AdmittedSignalRuntimePolicy, InstalledSignalRuntimePolicy,
    ParallelAdmissionPolicy, ResolvedSignalRuntimePolicy, SignalObservationCapturePlan,
    SignalRuntimePolicy, SignalRuntimePolicyAdmissionDenial, SignalRuntimePolicyCompilationDenial,
    SignalRuntimePolicyRequest,
};

#[cfg(test)]
pub mod advanced;
#[cfg(test)]
pub mod integration;

#[cfg(test)]
pub use self::adapters::*;
#[cfg(test)]
pub use self::core::*;
#[cfg(not(test))]
pub use self::core::{
    apply_installed_scoped_changes, mark_changed, mark_changed_with_regions, mark_dirty,
    mark_dirty_with_regions, resolve_signal_delta_threshold, AdmittedHostComputedReadSet,
    AfterCondition, Aspect, AspectMask, AspectVersion, AtOrAfterCondition, BoundedSignalInputs,
    BoundedTemporalReadyPromotionSummary, CanonicalChangedRegions, ChangedRegion,
    ClockAdvanceOrdinal, ClockAdvanceRequest, ClockAuthority, ClockCheckpointId, ClockDomain,
    ClockTick, CommittedHostComputedArtifact, ComparatorPolicyResolver, ConditionEvaluationContext,
    DebounceCondition, DeclaredSignalInput, DeferredTemporalEligibility,
    DeniedHostComputedEvaluation, DeniedHostComputedReadSet, DependencyEdge, EvaluationCondition,
    HostComputedApiFamily, HostComputedDenialClass, HostComputedDependencyPatch,
    HostComputedDescriptor, HostComputedDescriptorId, HostComputedDiagnosticsSummary,
    HostComputedEvaluationOutcome, HostComputedEvaluationRequest, HostComputedEvaluationResponse,
    HostComputedEvaluator, HostComputedFailure, HostComputedFailureClass, HostComputedOutcomeClass,
    HostComputedPreparedResponse, InstalledSignalAspectCapability,
    InstalledSignalAspectLoweringAuthority, InstalledSignalAspectSetCapability,
    InstalledSignalAuthorizationPolicy, InstalledSignalComparatorIdentity,
    InstalledSignalComparatorUse, InstalledSignalConditionDecision,
    InstalledSignalConditionIdentity, InstalledSignalConditionResolver,
    InstalledSignalConditionalContract, InstalledSignalGraphCapability,
    InstalledSignalNodeCapability, InstalledSignalScopedChange, InstalledSignalScopedChangeSet,
    InstalledSignalScopedChangeView, IntervalAnchor, IntervalCondition, IntervalPeriod,
    LoweredTemporalEligibility, MissedTickPolicy, NodeBuilder, NodeEvaluationResult, NodeId,
    NodeState, OutputChange, OutputIdentity, PartitionSubscription, PartitionToken,
    PreparedHostComputedEvaluation, ReadyTemporalEligibility, RuntimeClockBasis, ScopeCoverage,
    ScopePath, ScopePathError, SignalAspectLoweringOwner, SignalAspectLoweringOwnershipDenial,
    SignalAuthorizationClauseContract, SignalAuthorizationClauseObservation,
    SignalAuthorizationDecision, SignalAuthorizationDecisionEvidence, SignalAuthorizationDenial,
    SignalAuthorizationDependencyCardinality, SignalAuthorizationEvaluationCounters,
    SignalAuthorizationObservation, SignalAuthorizationPolicyDefinition,
    SignalAuthorizationPolicyIdentity, SignalAuthorizationRequirementContract,
    SignalAuthorizationRequirementObservation, SignalAuthorizationRuleContract,
    SignalAuthorizationRuleDecisionEvidence, SignalAuthorizationRuleEffect,
    SignalAuthorizationRuleObservation, SignalCheckpointDenial, SignalConditionalArtifactReuse,
    SignalConditionalArtifactReuseClass, SignalConditionalArtifactReusePolicy,
    SignalConditionalBaselineCompute, SignalConditionalComparatorClass,
    SignalConditionalComparatorPosition, SignalConditionalComparisonWork, SignalConditionalCompute,
    SignalConditionalCondition, SignalConditionalConditionClass,
    SignalConditionalContractDefinition, SignalConditionalContractDenial,
    SignalConditionalDecisionClass, SignalConditionalDecisionCounters,
    SignalConditionalDecisionEvidence, SignalConditionalDecisionIdentityKind,
    SignalConditionalDecisionProjectionIdentity, SignalConditionalExecutionAffinity,
    SignalConditionalExecutionAffinityComparisonMismatch,
    SignalConditionalExecutionAffinityMismatch, SignalConditionalExecutionFailure,
    SignalConditionalExecutionRequest, SignalConditionalSemanticComparisonMismatch,
    SignalConditionalSemanticContinuity, SignalConditionalSemanticMismatch,
    SignalConditionalVersionComparator, SignalDeltaThresholdContract, SignalError,
    SignalExecutionFailure, SignalExecutionStop, SignalExecutionStopReason, SignalGraph,
    SignalGraphLifecycleProbe, SignalInstalledScopedChangeDenial,
    SignalInstalledScopedChangeOutcome, SignalLeaseDenial, SignalPublicationDisposition,
    SignalPublicationProgress, SignalThresholdBoundary, SignalThresholdComparisonDomain,
    SignalThresholdValueFamily, StagedHostComputedArtifact, StaleAfterCondition,
    TemporalClockAdvanceSummary, TemporalCondition, TemporalDuration, TemporalEligibilityAuthority,
    TemporalExecutionSummary, TemporalReadyPromotionSummary, TemporalWakeAdmissionSummary,
    TemporalWakeOwner, TemporalWakeRetirementBatch, ThrottleCondition, ValidatedClockAdvance,
    VersionComparatorPolicy, VersionComparatorResolver, CORE_STORAGE_PROFILE_ID, MAX_ASPECTS,
};

#[cfg(test)]
pub use self::diagnostics::*;
#[cfg(not(test))]
pub use self::diagnostics::{diagnostics_for_graph, diagnostics_for_runtime};

pub use self::core::{AsyncCapableNode, OutputEquivalencePolicy};
#[cfg(test)]
pub use self::diagnostics::{
    DiagnosticsLevel as DiagnosticsTier, LineageEvent as LineageRecord, ReplayView as ReplaySlice,
};
pub use self::runtime::{
    KeyedRecipe, KeyedRecipeInstance, ObservationHandle, ObservationListener, ObservationPolicy,
    Recipe,
};

#[cfg(not(test))]
pub use self::history::RuntimeBranchId as SignalBranchId;
#[cfg(test)]
pub use self::history::{
    RuntimeBranch as SignalBranchHandle, RuntimeBranchId as SignalBranchId,
    RuntimeSnapshot as SignalSnapshotV1, RuntimeSnapshotMeta as SignalSnapshotMeta,
};

#[cfg(test)]
pub use self::runtime::*;
#[cfg(test)]
#[allow(deprecated)]
pub use self::runtime::{
    bridge_signal_branch_basis_trust_boundary, BoundaryBridgedSignalBranchBasisArtifact,
    SignalBranchBasis, SignalBranchBasisArtifact, SignalBranchBasisCompactExplanation,
    SignalBranchBasisDenial, SignalBranchBasisIdentity, SignalBranchBasisValidationOutcome,
    SignalBranchHeadPosture, SignalBranchRestorePosture, SignalBranchTransactionHead,
    StaleSignalBranchBasisArtifact,
};
#[cfg(not(test))]
#[allow(deprecated)]
pub use self::runtime::{
    mark_dirty_batch, BatchChange, BatchChangeResult, BatchChangeSession, ChangeBatch,
    ChangeBatchAdmission, History, IntervalWakeRegeneration, PlannedSignalBranchRetirement,
    PlannedSignalBranchRetirementBatch, PreviousValueRevision, ReadyTemporalWake, RecipeInstance,
    RetiredTemporalWake, RunSummary, RuntimeConfig, RuntimePolicy, ScheduledTemporalWake,
    SignalBranchRetirementBatchReceipt, SignalBranchRetirementReason,
    SignalBranchRetirementReceipt, SignalObservationAdmissionDenial, SignalObservationCompletion,
    SignalObservationRequest, SignalObservationSession, SignalObservationSurface, SignalRuntime,
    SignalTransaction, TemporalFrontierSnapshot, TemporalPreviousValueAccess,
    TemporalPreviousValueReference, TemporalRetiredWakeCompactionReport, TemporalWakeId,
    TemporalWakeReschedule, TemporalWakeRetirementReason, TemporalWakeReuse, TemporalWakeSummary,
    TransactionOutcome, TransactionResult, TransactionTiming, WakeOrdinal,
};
#[cfg(test)]
#[allow(deprecated)]
pub use self::runtime::{
    ChangeBatch as DirtyBatch, History as RuntimeHistory, KeyedRecipe as KeyedComputation,
    KeyedRecipeInstance as DefinedKeyedComputation, RecipeFamily as ComputationFamily,
    RecipeInstance as DefinedComputation, RunSummary as EvaluationSummary,
    RuntimeCheckpointPolicy as CheckpointPolicy, RuntimeConfig as SignalRuntimeConfig,
    RuntimeRunRequest as RuntimeExecutionRequest, RuntimeTierPolicy as TierPolicy,
    SemanticBatchCommit, TransactionRunRequest as TransactionExecutionRequest,
};
#[cfg(test)]
pub use self::specialist::{
    CheckedEvaluationContext, ComparatorPolicy as VersionComparatorPolicy,
    ComparatorResolver as VersionComparatorResolver, ConditionEvaluationContext, ConditionResolver,
    DefaultConditionResolver, EvaluationContext, EvaluationOutput,
    PlannedRun as PreparedEvaluation, ReadView as ExecutionReadView,
    RunMode as EvaluationRequestMode, TemporalConditionResolver,
};
#[cfg(not(test))]
pub use self::specialist::{EvaluationContext, RunMode};

#[cfg(not(test))]
pub use self::async_node::*;
#[cfg(test)]
pub use crate::data::comparator::DefaultComparatorPolicyResolver;
#[cfg(test)]
pub use crate::data::comparator::DefaultComparatorResolver;
#[cfg(test)]
pub use crate::data::dependency::CanonicalDependencies;
#[cfg(test)]
pub use crate::data::graph::{GcPressure, ObservationLevel};
#[cfg(test)]
pub use crate::data::output::MemoizedResultOrigin;
#[cfg(test)]
pub use crate::data::{async_node::certification::*, resource::certification::*};

#[cfg(not(test))]
pub use self::resource::{node::*, runtime::*, runtime_reports::*};
pub use crate::data::resource::{
    ResourceReplayAvailabilityClass, ResourceReplayAvailabilityDenialClass,
    ResourceReplayAvailabilityReport, ResourceReplayDecisionClass, ResourceReplayDecisionPlan,
    ResourceReplayPolicyDeclaration,
};

#[cfg(test)]
pub use crate::data::trace::{CausalityMetadata, RetainedDiagnosticArtifact};
#[cfg(test)]
pub use crate::logic::evaluation::IntoEvaluationOutput;
#[cfg(test)]
pub use crate::logic::events::*;
pub use crate::logic::explain::NodeExplanation;
#[cfg(test)]
pub use crate::logic::explain::{
    CausalDisposition, ConditionDecision, ScopeProvenanceKind, UpstreamCause,
};
#[cfg(test)]
pub use crate::logic::planner::*;
#[cfg(test)]
pub use crate::logic::transaction::{DecisionDetail, DecisionRecord};
#[cfg(test)]
pub use crate::presentation::boundaries::contracts::*;
#[cfg(test)]
pub use crate::presentation::boundaries::transaction_contract::*;
#[cfg(test)]
pub use crate::presentation::harness::*;
pub use crate::presentation::metrics::{GraphMetrics, RuntimeMetrics};
#[cfg(test)]
pub use crate::presentation::outputs::deployment::*;
#[cfg(test)]
pub use crate::state::{
    SignalSnapshotId, SnapshotArtifactRestoreMode, SnapshotDependencyRestoreMode,
    SnapshotRestoreCoarseReason, SnapshotRestoreIntent, SnapshotStateRestoreMode,
};
#[cfg(test)]
pub use crate::tests::support::GraphDependencyBatchExt;

pub use crate::data::retained_storage::{
    observed_signal_request_work_on_this_thread_for_test,
    signal_request_charges_on_this_thread_for_test,
    signal_request_refusals_on_this_thread_for_test, SignalRequestWorkObservation,
};

pub use crate::logic::transaction::SignalRuntimeDiagnosticsSummary;

pub use crate::logic::transaction::{VolatileInputObservation, VolatileInputValue};
