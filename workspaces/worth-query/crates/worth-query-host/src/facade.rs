#![doc = include_str!("facade/contract.md")]
#![doc = include_str!("facade/primary_graph_authority.md")]

pub use worth_execution::report::{
    DenialClass, DiagnosticDetail, Disposition, OperatorReport, ReportCode, ReportProjection,
    Reportable, RetryHint,
};
pub use worth_execution::MonotonicDeadline;
pub use worth_query_admission::facade as admission;
pub use worth_query_declaration::facade as declaration;
pub use worth_query_declaration::{
    worth_query_access_fragment, worth_query_application_query,
    worth_query_authentication_audience, worth_query_authentication_method, worth_query_capability,
    worth_query_capability_context, worth_query_capability_provenance,
    worth_query_disclosure_classification, worth_query_effect, worth_query_identity_namespace,
    worth_query_operation, worth_query_operation_emits, worth_query_operation_reads,
    worth_query_operation_writes, worth_query_portable_type, worth_query_principal_binding,
    worth_query_principal_issuer, worth_query_structured_value_binding, worth_query_workflow,
};
/// Explain saved query results and authored source operations: start with
/// [`application_entry::WorthQueryApplicationRequest::inspect`] or `inspect_source`. Each
/// execution checks current inspection permission; a saved original keeps no grant.
pub use worth_query_execution::facade::application_inspection as causal_inspection;
pub mod audit;
pub use worth_query_execution::facade::{application_contribution, application_discovery};
pub use worth_query_execution::facade::{application_installation, application_invariants};
/// Native checkpoint refusal facts carried by Query installation denials.
pub mod checkpoint_recovery {
    pub use worth_foundational::facade::{BoundaryProtocolIdentity, BoundaryProtocolVersion};
    pub use worth_query_execution::facade::primary_graph::{
        DurabilityError, RecoveryFailureClass, RelationalRecoveryStop,
    };
}
pub mod application_naming;
#[cfg(feature = "schedules")]
pub mod local_calendar;
pub mod ordered_index;
/// Shared scope access grants and authenticated single-owner remote transport.
#[cfg(feature = "remote-sessions")]
pub mod shared_access;
pub use crate::application_home::{
    discard_home, ApplicationHomeQueryRootDenial, GestureRecoveryDenial, HomeBranches,
    HomeCustodyReadmissionDenial, HomeCustodyRetry, HomeOpenPhase, HomeStreams,
    HomeWorldAccessDenial, NoHomeProgramTransition, PreviewMode, QueryHomeProgramActivationDenial,
    UnadmittedHomeQueryCustodyRefused, UnadmittedHomeQueryService, WorldCompositionRetained,
    WorthQueryApplicationHome, WorthQueryApplicationHomeCheckpoint,
    WorthQueryApplicationHomeCheckpointDenial, WorthQueryApplicationHomeCheckpointInspection,
    WorthQueryApplicationHomeCheckpointJournalObservation,
    WorthQueryApplicationHomeCheckpointLimits, WorthQueryApplicationHomeCloseOutcome,
    WorthQueryApplicationHomeClosePhase, WorthQueryApplicationHomeCloseRefused,
    WorthQueryApplicationHomeCloseReport, WorthQueryApplicationHomeClosed,
    WorthQueryApplicationHomeDiscardDenial, WorthQueryApplicationHomeLocation,
    WorthQueryApplicationHomeOpenRefused, WorthQueryApplicationHomeOpeningCloseRefused,
    WorthQueryApplicationHomeOpeningClosed, WorthQueryApplicationHomeRequest,
    WorthQueryApplicationHomeTransitionRequired, WorthQueryDirectoryOpenDenial,
    WorthQueryDirectoryOpenRetired, WorthQueryHomeCloseOptions, WorthQueryHomeClosePolicyRefused,
    WorthQueryHomeConfig, WorthQueryHomeOpenDisposition, WorthQueryHomeProgramTransition,
    WorthQueryHomeProgramTransitionDenial, WorthQueryHomeProgramTransitionOpenPhase,
    WorthQueryHomeProgramTransitionOpenRefused, WorthQueryHomeProgramTransitionPlan,
    WorthQueryHomeProgramTransitionStep, WorthQueryHomeRetirement,
    WorthQueryHomeRetirementDenialCause, WorthQueryHomeRetirementStop,
    WorthQueryMaintenanceExecutionMode, WorthQueryPreviewAdoptDenial,
    WorthQueryPreviewAdoptFailure, WorthQueryPreviewDiscardDenial, WorthQueryPreviewDiscardFailure,
    WorthQueryPreviewFork, WorthQueryPreviewForkDenial, DEFAULT_HOST_EXECUTION_POLICY,
    DEFAULT_HOST_EXECUTION_WORK_CEILING,
};
/// Non-blocking owned-session calls and push commit notification for a Home.
pub use crate::background::{
    call_worker::DEFAULT_BACKGROUND_QUEUE_CAPACITY,
    commit_watch::{
        WorthQueryCommitWatchDenial, WorthQueryCommitWatchGuard, WorthQueryCommittedBasisVersion,
    },
    pending::{WorthQueryBackgroundDenial, WorthQueryPending},
};
/// Runtime principal onboarding refusals for `worth_query_principal_registry!`.
pub mod principal_registry {
    pub use crate::principal_registry::WorthQueryPrincipalRegistryRefusal;
}
/// Fact-free "who may act?": verdicts from the installed policy decisions, no fact retained.
pub mod eligibility;
/// Reusable authenticated Host session and typed whole-result / managed-index live handles.
pub use worth_runtime_bridge::facade::{
    BridgeConditionalCausalObservation, BridgeLiveDeliveryBatch, BridgePreviewActiveSubscription,
    BridgePreviewSessionHandle, BridgePreviewSubscriptionDenial,
};
pub mod writeback;
#[cfg(feature = "workflows")]
pub use crate::application_home::WorthQueryWorkflowHomeBindingRefused;
pub use crate::session::compute::{
    ComputeBudget, ComputeProgress, ManagedComputeDenial, ManagedComputeHandle, ManagedComputeJob,
    ManagedComputeStep, SessionCompute, WorthQueryDryRunReceipt,
};
pub use crate::session::snapshot::WorthQuerySnapshotAtHeadDenial;
pub use crate::session::{
    GovernedManagedWatch, WorthQueryAutoIdempotencyKey, WorthQueryHostSession,
    WorthQueryLocalSessionDenial, WorthQueryOwnedLiveSubscription, WorthQueryOwnedSession,
    WorthQueryOwnedSessionDenial, WorthQueryOwnedSessionSnapshot, WorthQueryPage,
    WorthQueryPageCursor, WorthQueryPreviewSubscription, WorthQueryPreviewSubscriptionDenial,
    WorthQueryReadDenial, WorthQuerySessionCommit, WorthQuerySessionIndexedQuery,
    WorthQuerySessionPrincipalSource, WorthQuerySessionQuery, WorthQuerySessionRunDenial,
    WorthQuerySessionSnapshot, WorthQuerySessionSnapshotDenial, WorthQueryTypedLiveCloseDenial,
    WorthQueryTypedLiveRefreshDenial, WorthQueryTypedLiveSubscription,
    WorthQueryTypedManagedIndexRefreshDenial, WorthQueryTypedManagedIndexWatch,
};
pub use crate::session::{
    OperationWorkLedger, OwnedSessionWorkspace, PrincipalModel, RecoveryProgression, SessionAudit,
    SessionAuditDenial, SessionAuthority, SessionBatch, SessionCollection, SessionLive,
    SessionLiveObservation, SessionRecovery, SessionResourceCloseDenial, SessionResources,
    SessionWorkLedger,
};
#[cfg(feature = "gestures-undo")]
pub use crate::session::{
    OwnedPreviewSubscription, OwnedWorkspaceGesture, WorkspaceGestureAdoptDenial,
};
#[cfg(feature = "schedules")]
pub use crate::session::{
    SessionLiveCause, SessionLiveClock, SessionLiveClockDenial, SessionSchedule,
    SessionScheduleDenial,
};
#[cfg(feature = "persistent-naming")]
pub use crate::session::{SessionNaming, SessionNamingReadDenial};
#[cfg(feature = "workflows")]
pub use crate::session::{
    SessionWorkflows, WorthQuerySessionWorkflowBirth, WorthQuerySessionWorkflowBirthDenial,
    WorthQuerySessionWorkflowOperationDenial,
};
pub use crate::worth_query_principal_registry;
#[cfg(feature = "remote-sessions")]
pub use crate::{worth_query_remote_codec, worth_query_scope_access, worth_query_shared_access};
/// Read-only observations for facade-only certification; these reports grant no authority.
pub use worth_query_execution::facade::{
    certification, convergence_epoch, installed, primary_graph, product, runtime,
    worth_query_application_program,
};
pub use worth_query_installation::facade as domain;
pub use worth_query_installation::facade::{
    inspect_installed_graph_obligations, WorthQueryGraphObligationAdoptionDenial,
    WorthQueryGraphObligationAdoptionDenialKind, WorthQueryGraphObligationAdoptionProof,
    WorthQueryGraphObligationAdoptionRow,
};
/// Typed refusals from binding an installed schema and compiling its members.
pub use worth_query_installation::facade::{
    WorthQueryAftermathInstallationDenial, WorthQueryAftermathInstallationDenialKind,
    WorthQueryApplicationOperationInstallationDenial,
    WorthQueryApplicationOperationInstallationDenialKind,
    WorthQueryApplicationQueryInstallationDenial, WorthQueryApplicationQueryInstallationDenialKind,
    WorthQueryInstalledApplicationSchemaDenial, WorthQueryInstalledApplicationSchemaDenialKind,
};
pub use worth_query_installation::worth_query_conditional_node;
#[doc(hidden)]
pub use worth_query_macros::__worth_query_access_write_markers;
#[cfg(feature = "schedules")]
pub use worth_query_macros::WorthQueryRecurringRule;
#[cfg(feature = "persistent-naming")]
pub use worth_query_macros::{ApplicationNameDiscriminator, WorthQueryNameRole};
pub use worth_query_macros::{
    WorthBinaryValue, WorthManagedIndex, WorthQuery, WorthQueryAbilities, WorthQueryAction,
    WorthQueryComponentSet, WorthQueryContext, WorthQueryDerived, WorthQueryDerivedRelation,
    WorthQueryEdit, WorthQueryFeature, WorthQueryFeatureDependsOn, WorthQueryFiniteCase,
    WorthQueryInvariant, WorthQueryOneOf, WorthQueryProducer, WorthQueryProgram,
    WorthQueryProjectedDomain, WorthQueryProjection, WorthQueryReading, WorthQueryRecord,
    WorthQueryRelation, WorthQueryResource, WorthQueryRow, WorthQueryScalar, WorthQuerySchema,
    WorthQueryVocabulary,
};
#[cfg(feature = "archives")]
/// Store-neutral release archive codecs and untrusted package descriptors.
///
/// ```
/// use worth_query_host::packages::{decode_package_archive, WorthQueryPackageArchiveLimits};
/// assert!(decode_package_archive(&[], WorthQueryPackageArchiveLimits::DEFAULT).is_err());
/// ```
pub use worth_query_package_archive::facade as packages;
pub mod publication;
/// Whole-Home forks and what they may reach.
pub mod forks {
    pub use crate::application_home::environment_fork::*;
}
/// Named branches, immutable tags and branch protection.
pub mod branches {
    pub use crate::application_home::branch_catalog::*;
}
/// Read-only Home diagnostics: schema catalog, storage health and the
/// session principal's branch capabilities.
pub mod diagnostics {
    pub use crate::application_home::branch_catalog::BranchCapabilitySummary;
    pub use crate::application_home::diagnostics::*;
    pub use worth_query_execution::facade::application_home_integration::WorthQueryReachabilityClosureState;
    pub use worth_relational::facade::indexes::ReachabilityOverBudget;
}
/// A schema-driven, read-only inspector of a session's branch or a pinned
/// snapshot, governed by the program's branch authorization.
pub mod inspect {
    pub use crate::application_home::branch_catalog::inspect::*;
}
/// Physical storage and retained frontier capabilities for a Home.
pub mod storage {
    pub use crate::application_home::storage::*;
}
pub use worth_query_publication::facade::application_entry;
pub use writeback::QueryTruthWritebackAuthority;
/// Relational data for a Home transition author, without owner authority.
pub mod historical_cursor;
pub mod home_program_transition;
/// Declarative Directory Home program transitions (`worth_query_program_transition!`),
/// single-call open-with-transition helpers, and package-default build identity resolution.
pub mod program_transition;
/// Existing owner refusal vocabulary for retained Home custody and Directory checkpoints.
pub use crate::application_home::{ApplicationHomeCheckpointDenial, ApplicationHomeCloseDenial};
/// The typed physical causes returned by a Home's `physical_refusal`.
pub use crate::application_home::{
    ApplicationHomePhysicalRefusal, ApplicationHomePhysicalRefusalKind,
    ApplicationHomePhysicalStage, ApplicationHomeServingOpenCause,
    ApplicationHomeServingOpenRefusal,
};
/// End-user refusal summaries: `denial.user_message()` for UIs, `{denial:?}` for logs;
/// an application rule's own structured refusal: `denial.domain_refusal()`.
pub use crate::refusal_summary::{
    WorthQueryDomainRefusal, WorthQueryDomainRefusalCarrier, WorthQueryDomainRefusalDenial,
    WorthQueryRefusalCategory, WorthQueryRefusalSummary, WorthQueryUserFacingRefusal,
    WORTH_QUERY_DOMAIN_REFUSAL_CODE_MAXIMUM_BYTES,
    WORTH_QUERY_DOMAIN_REFUSAL_MESSAGE_MAXIMUM_BYTES,
};
/// Interactive custody of one source-only command or correction across frames.
pub use crate::source_custody::{
    WorthQueryAnySourceCompletion, WorthQueryAnySourceCustody, WorthQueryAnySourceCustodyStep,
    WorthQueryAnyTerminalSourceEvidence, WorthQuerySourceCustody, WorthQuerySourceCustodyPending,
    WorthQuerySourceCustodyPhase, WorthQuerySourceCustodyStep, WorthQuerySourceCustodyWithdrawal,
};
#[cfg(feature = "schedules")]
pub mod temporal_contribution;
pub mod undo;
pub mod world_management;
pub use worth_foundational::facade::{CanonicalDigestId, DurableOwnerFamily};
/// Typed refusal from fresh authored-program installation before Home service.
pub use worth_query_execution::facade::application_home_integration::QueryHomeSignalProgramPreparationDenial;
pub use worth_runtime_world::facade::{
    RuntimeWorldBudgetDenial, RuntimeWorldBudgetResource, RuntimeWorldCloseDenial,
    RuntimeWorldServiceDenial,
};

pub use worth_execution::workers::ExecutionPlacement;
pub use worth_query_execution::facade::application_home_integration::{
    ParallelAdmissionPolicy, SignalDiagnosticsTier, SignalRuntimeDiagnosticsSummary,
    SignalRuntimePolicy, WorthQuerySignalRuntimeDiagnosticsDenial,
};
pub use worth_query_execution::facade::application_home_integration::{
    WorthQueryRetainedStorageDiagnostics, WorthQueryRetainedStorageDiagnosticsDenial,
};
pub use worth_runtime_bridge::facade::{
    BridgeDiagnosticsRetentionBudget, BridgeDiagnosticsTier, BridgeHistoricalEvaluationExplanation,
    BridgePolicyProvenanceReport, BridgePolicyProvenanceReportRow, BridgeRouteExplanation,
    BridgeRuntimePosture, BridgeStandardDiagnosticsExplanation,
};
pub use worth_runtime_world::facade::RuntimeWorldExecutionPlacement;
pub mod workspace {
    #[cfg(feature = "gestures-undo")]
    pub use crate::session::feature_refresh::{
        WorthQueryFeatureRefreshDenial, WorthQueryFeatureRefreshFailure,
        WorthQueryFeaturesRefreshed, WorthQuerySessionIntent,
    };
    pub use crate::session::workspace::{ProductRef, SessionWorkspace, SessionWorkspaceDenial};
    #[cfg(feature = "gestures-undo")]
    pub use crate::session::{workspace::PersonalWorkspacePermit, WorkspaceHeadReceipt};
}

pub mod connectivity {
    pub use crate::session::connectivity::*;
}
