#![doc = include_str!("facade/contract.md")]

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
pub mod local_calendar;
pub mod ordered_index;
/// Shared scope access grants and authenticated single-owner remote transport.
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
    WorthQueryApplicationHomeTransitionRequired, WorthQueryAuthoredSignalPreservationOutcome,
    WorthQueryCrossBranchHomeDenial, WorthQueryDirectoryOpenDenial, WorthQueryDirectoryOpenRetired,
    WorthQueryHomeCloseOptions, WorthQueryHomeClosePolicyRefused, WorthQueryHomeConfig,
    WorthQueryHomeOpenDisposition, WorthQueryHomeProgramTransition,
    WorthQueryHomeProgramTransitionDenial, WorthQueryHomeProgramTransitionOpenPhase,
    WorthQueryHomeProgramTransitionOpenRefused, WorthQueryHomeProgramTransitionPlan,
    WorthQueryHomeProgramTransitionStep, WorthQueryHomeProgramTransitionTargetCustody,
    WorthQueryHomeRetirement, WorthQueryHomeRetirementDenialCause, WorthQueryHomeRetirementStop,
    WorthQueryMaintenanceExecutionMode, WorthQueryPreviewAdoptDenial,
    WorthQueryPreviewAdoptFailure, WorthQueryPreviewDiscardDenial, WorthQueryPreviewDiscardFailure,
    WorthQueryPreviewFork, WorthQueryPreviewForkDenial, WorthQueryWorkflowHomeBindingRefused,
    DEFAULT_HOST_EXECUTION_POLICY, DEFAULT_HOST_EXECUTION_WORK_CEILING,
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
    pub use crate::principal_registry::{
        PrincipalRegistryKindTransfer, PrincipalRegistryMigration,
        PrincipalRegistryMigrationDenial, WorthQueryPrincipalRegistryRefusal,
    };
}
/// Fact-free "who may act?": verdicts from the installed policy decisions, no fact retained.
pub mod eligibility;
/// Reusable authenticated Host session and typed whole-result / managed-index live handles.
pub use worth_runtime_bridge::facade::{
    BridgeConditionalCausalObservation, BridgeLiveDeliveryBatch, BridgePreviewActiveSubscription,
    BridgePreviewSessionHandle, BridgePreviewSubscriptionDenial,
};
pub mod writeback;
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
    WorthQuerySessionPrincipalSource, WorthQuerySessionQuery, WorthQuerySessionReadBasis,
    WorthQuerySessionRunAndPinDenial, WorthQuerySessionRunDenial, WorthQuerySessionSnapshot,
    WorthQuerySessionSnapshotDenial, WorthQueryTypedLiveCloseDenial,
    WorthQueryTypedLiveRefreshDenial, WorthQueryTypedLiveSubscription,
    WorthQueryTypedManagedIndexRefreshDenial, WorthQueryTypedManagedIndexWatch,
};
pub use crate::session::{
    OperationWorkLedger, OwnedPreviewSubscription, OwnedSessionWorkspace, OwnedWorkspaceGesture,
    PrincipalModel, ReadWork, RecoveryProgression, SessionAudit, SessionAuditDenial,
    SessionAuthority, SessionBatch, SessionCollection, SessionLive, SessionLiveCause,
    SessionLiveClock, SessionLiveClockDenial, SessionLiveObservation, SessionNaming,
    SessionNamingReadDenial, SessionRecovery, SessionResourceCloseDenial, SessionResources,
    SessionSchedule, SessionScheduleDenial, SessionScheduleWake, SessionWorkLedger,
    SessionWorkflows, WorkspaceGestureAdoptDenial, WorkspaceGestureAdoption,
    WorthQuerySessionWorkflowBirth, WorthQuerySessionWorkflowBirthDenial,
    WorthQuerySessionWorkflowOperationDenial,
};
pub use crate::{
    worth_query_principal_registry, worth_query_remote_codec, worth_query_scope_access,
    worth_query_shared_access,
};
/// Import the footprint trait and its derive together for a memoized answer.
///
/// ```
/// use worth_query_host::facade::MemoFootprint;
///
/// #[derive(MemoFootprint)]
/// struct Summary {
///     title: String,
///     tags: Vec<String>,
/// }
///
/// let mut tags = Vec::with_capacity(4);
/// tags.push("reviewed".to_owned());
/// let title = "Summary".to_owned();
/// let expected = title.capacity()
///     + tags.capacity() * size_of::<String>()
///     + tags[0].capacity();
/// assert_eq!(Summary { title, tags }.owned_retained_bytes(), expected);
/// ```
pub use primary_graph::MemoFootprint;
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
/// Declares a reading and its optional read-only operation.
///
/// ```
/// use worth_query_decl::facade::{
///     WorthQuerySchema, application_schema::*, worth_query_ability,
/// };
/// use worth_query_host::facade::{MemoFootprint, WorthQueryReading};
///
/// #[derive(WorthQuerySchema)]
/// #[worth_query(schema, owner = "example.items", members(Item))]
/// struct Items;
///
/// #[derive(WorthQuerySchema)]
/// #[worth_query(entity, aspects())]
/// struct Item;
///
/// worth_query_ability!(ViewItem scoped_to Item, in Items);
///
/// #[derive(MemoFootprint)]
/// struct Summary(String);
///
/// #[derive(WorthQueryReading)]
/// #[worth_query(
///     schema = Items, identity = "items.summary.v1", scope = Item,
///     reads(entities(Item), authorize(ViewItem)),
///     memoize(capacity = 16, bytes = 65_536, disclosure_scope_key = principal),
/// )]
/// struct Summarize;
///
/// # use worth_query_host::facade::primary_graph::{
/// #     InspectProjectionReader, WorthQueryInvariantEntityIdentity, WorthQueryReading,
/// # };
/// # use worth_query_host::facade::application_contribution::{
/// #     WorthQueryManagedComputationCheckpoint, WorthQueryManagedComputationDenial,
/// # };
/// # impl WorthQueryReading<Items> for Summarize {
/// #     type Observation = ();
/// #     type Value = Summary;
/// #     fn observe(&self, _: &mut InspectProjectionReader<'_, '_, Items, SummarizeRead>,
/// #         _: &WorthQueryInvariantEntityIdentity<Items, Item>, _: &(),
/// #     ) -> Result<(), Self::Stopped> { Ok(()) }
/// #     fn compute(&self, _: (), _: &mut WorthQueryManagedComputationCheckpoint<'_>)
/// #         -> Result<Summary, WorthQueryManagedComputationDenial<Self::Stopped>>
/// #     { Ok(Summary("item".to_owned())) }
/// # }
/// fn authorizes_item_view<Operation: ApplicationOperationAuthorization<
///     Items, Mode = RequiresAbilities<(ViewItem,)>
/// >>() {}
/// authorizes_item_view::<SummarizeRead>();
/// ```
pub use worth_query_macros::WorthQueryReading;
pub use worth_query_macros::*;
/// Store-neutral release archive codecs and untrusted package descriptors.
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
pub use branches::{
    BranchLiveGraph, BranchLiveObservation, BranchReadingDelivery, BranchReadingWatch,
    BranchReadingWatchDenial, BranchSignalComparison, BranchSignalComparisonDenial,
    BranchSignalRoot, SignalReadingInputs, SignalReadingTopology, WorthQuerySignalReadingEvaluator,
};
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

/// Governed relational blob streaming.
pub mod blobs {
    pub use crate::application_home::storage::{
        BlobError, BlobEtag, BlobHead, BlobKey, BlobNamespace, BlobPutOptions, BlobReclaimReport,
        BlobWritePrecondition,
    };
    pub use crate::session::blobs::{
        AuthorizedBlobReader, BlobAccessDenial, ResumableStagePatch, ResumableUpload,
        ResumableUploadDenial, SessionBlobs, StagedBlobWriter,
    };
    pub use worth_query_declaration::facade::blobs::{BlobField, BlobFieldColumnSelector};
    pub use worth_query_execution::facade::blobs::PendingBlobAttachment;
    pub use worth_runtime_world::facade::{BlobRef, StagedBlob, StagedBlobId};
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
pub mod temporal_contribution;
pub mod undo;
pub use worth_query_execution::facade::product::{
    ExpectedHeadDecodeError, WorthQueryExpectedHead as ExpectedHeadToken,
};
pub mod world_management;
pub use worth_foundational::facade::DurableOwnerFamily;
pub use worth_foundational_identities::facade::CanonicalDigestId;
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
    pub use crate::session::feature_refresh::{
        WorthQueryFeatureRefreshDenial, WorthQueryFeatureRefreshFailure,
        WorthQueryFeaturesRefreshed, WorthQuerySessionIntent,
    };
    pub use crate::session::workspace::{
        PersonalWorkspacePermit, ProductRef, SessionWorkspace, SessionWorkspaceDenial,
    };
    pub use crate::session::WorkspaceHeadReceipt;
}

pub mod connectivity {
    pub use crate::session::connectivity::*;
}
pub mod observed {
    pub use crate::session::ObservedWatch;
    pub use crate::session::{
        ObservedDenial, ObservedIngestReceipt, ObservedReader, SessionObserved,
    };
    pub use worth_query_declaration::facade::application_schema::observed::{
        ObservedCapacityPolicy, ObservedCoalesce, ObservedPublication, ObservedValue,
        WorthObservedChannel,
    };
    pub use worth_query_execution::facade::observed::{
        ObservedReadingChannel, ObservedReadingDenial,
    };
}

pub use crate::application_home::SecretHomeOpenDenial;
#[doc(hidden)]
pub use crate::application_home::{
    ApplicationHomeDispatchJournalDenial, ApplicationHomeDispatchJournalOperation,
    ApplicationHomeDispatchPublication, HomeBranchAudit, HomeBranchJournals, HomeCustodyPrincipal,
    HomeForkCatalog, HomeForkDenial, HomeForkForker, HomeForkId, HomeForkManifest,
    HomeQueryJournalOwners,
};
pub use crate::session::SessionSecrets;
pub use worth_foundational::facade::{
    KeyManagementProvider, KeyVersion, KmsError, KmsScopeName, LocalSealedKmsProvider,
    RevealedSecret, SecretCustodyDenial, SecretFieldSummary, ZeroizingDek,
};
pub use worth_query_execution::facade::application_installation::{
    SecretRotationAuthorization, SecretRotationDenial, SecretRotationReport,
};
pub use worth_query_execution::facade::eligibility::SecretRevealDenial;
