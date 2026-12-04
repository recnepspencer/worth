//! Core provider-session protocol denial, stop, stage, and recovery posture enums.

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryProviderSessionRecoveryPosture {
    Closed,
    RecoveryRequired,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryProviderSessionProtocolStage {
    PlanAdmission,
    PlanReadmission,
    SessionPreparation,
    StagedPreparation,
    Commit,
    Abort,
}

/// The request control condition that stopped provider execution before publication.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryProviderSessionControlStopKind {
    Cancelled,
    TimedOut,
}

/// A provider-session refusal that preserves its protocol or execution cause.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryProviderSessionDenialKind {
    /// Retained content disagreed with its certified identity.
    ContentInconsistency,
    /// Exact Native content refusal, distinct from request/resource stops.
    Content(worth_relational::facade::content::RelationalContentRejection),
    /// The selected root refused the requested projection contract.
    ProjectionContract {
        denial: worth_relational::facade::runtime::RelationalProjectionContractDenial,
        partition_identity: Option<u64>,
    },
    /// Retained history could not supply the requested visibility basis.
    HistoricalVisibility {
        denial: worth_relational::facade::runtime::HistoricalVisibilityDenial,
        partition_identity: Option<u64>,
    },
    StorageUnavailable(worth_relational::facade::storage::RelationalStorageUnavailable),
    ForeignOperationAttempt,
    ForeignExecutionBasis,
    ForeignGraphAuthority,
    StaleIncarnation,
    UndeclaredOperationScope,
    ResourceEnvelopeMismatch,
    /// An execution refusal retains Query's shared resource vocabulary.
    ExecutionResource {
        denial: crate::computation_denial::WorthQueryManagedComputationResourceDenial,
        partition_identity: Option<u64>,
        /// The refusing ancestor, only for a policy memory reservation.
        policy_ancestor: Option<u32>,
    },
    ExecutionNestedPatternStopped {
        partition_identity: Option<u64>,
    },
    ExecutionWorkerPanicked {
        partition_identity: Option<u64>,
    },
    ExecutionIdentitiesNotCanonical {
        partition_identity: Option<u64>,
    },
    /// A custom invariant declined the checked preparation contract.
    ExecutionUncheckedCustomKernel {
        partition_identity: Option<u64>,
    },
    ActiveSnapshotCapacityExhausted {
        maximum_active_snapshots: usize,
    },
    RetentionCapacityExhausted,
    RetentionIdentityExhausted,
    SnapshotIdentityExhausted,
    CandidateIdentityExhausted,
    IndexMaintenanceBudgetExceeded,
    IndexGenerationIdentityExhausted,
    /// A declared reachability closure would exceed its `max_depth` or
    /// `max_pairs`; the commit is refused with its closure.
    ReachabilityCapacityExceeded,
    ProviderIdentityMismatch,
    SessionProtocolUnsupported,
    AllocationDenied,
    ProviderRejected,
    RelationalPreEffect(crate::relational_commit_denial::RelationalPreEffectDenial),
    /// Canonical output membership disagreed before the World transition.
    OutputCorrespondenceMismatch {
        cause: crate::output_projection_denial::WorthQueryApplicationOutputProjectionDenial,
    },
    ProviderPanicked,
    TokenNotMintedForPlan,
    EmptyPhysicalSessionIdentity,
    SessionIdentityExhausted,
}

worth_query_admission::query_denial_report!(WorthQueryProviderSessionControlStopKind, denial => {
    use worth_query_admission::query_denial_description as description;
    match denial {
        Self::Cancelled => description!(
            "query.contracts.provider_session_control_stop.cancelled",
            Cancelled,
            "Provider session control stop: cancelled.",
        ),
        Self::TimedOut => description!(
            "query.contracts.provider_session_control_stop.timed_out",
            DeadlineElapsed,
            "Provider session control stop: timed out.",
        ),
    }
});

impl std::error::Error for WorthQueryProviderSessionControlStopKind {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        None
    }
}

worth_query_admission::query_denial_report!(WorthQueryProviderSessionDenialKind, denial => {
    use worth_query_admission::query_denial_description as description;
    match denial {
        Self::ContentInconsistency => description!(
            "query.contracts.provider_session_denial.content_inconsistency",
            Defect,
            "Provider session denial: content inconsistency.",
        ),
        Self::Content(..) => description!(
            "query.contracts.provider_session_denial.content",
            InvalidInput,
            "Provider session denial: content.",
        ),
        Self::ProjectionContract { .. } => description!(
            "query.contracts.provider_session_denial.projection_contract",
            InvalidInput,
            "Provider session denial: projection contract.",
        ),
        Self::HistoricalVisibility { .. } => description!(
            "query.contracts.provider_session_denial.historical_visibility",
            InvalidInput,
            "Provider session denial: historical visibility.",
        ),
        Self::StorageUnavailable(..) => description!(
            "query.contracts.provider_session_denial.storage_unavailable",
            Unavailable,
            "Provider session denial: storage unavailable.",
        ),
        Self::ForeignOperationAttempt => description!(
            "query.contracts.provider_session_denial.foreign_operation_attempt",
            Conflict,
            "Provider session denial: foreign operation attempt.",
        ),
        Self::ForeignExecutionBasis => description!(
            "query.contracts.provider_session_denial.foreign_execution_basis",
            Conflict,
            "Provider session denial: foreign execution basis.",
        ),
        Self::ForeignGraphAuthority => description!(
            "query.contracts.provider_session_denial.foreign_graph_authority",
            Conflict,
            "Provider session denial: foreign graph authority.",
        ),
        Self::StaleIncarnation => description!(
            "query.contracts.provider_session_denial.stale_incarnation",
            Conflict,
            "Provider session denial: stale incarnation.",
        ),
        Self::UndeclaredOperationScope => description!(
            "query.contracts.provider_session_denial.undeclared_operation_scope",
            InvalidInput,
            "Provider session denial: undeclared operation scope.",
        ),
        Self::ResourceEnvelopeMismatch => description!(
            "query.contracts.provider_session_denial.resource_envelope_mismatch",
            Conflict,
            "Provider session denial: resource envelope mismatch.",
        ),
        Self::ExecutionResource { denial, .. } => description!(
            "query.contracts.provider_session_denial.execution_resource",
            from denial,
            "Provider session denial: execution resource.",
        ),
        Self::ExecutionNestedPatternStopped { .. } => description!(
            "query.contracts.provider_session_denial.execution_nested_pattern_stopped",
            InvalidInput,
            "Provider session denial: execution nested pattern stopped.",
        ),
        Self::ExecutionWorkerPanicked { .. } => description!(
            "query.contracts.provider_session_denial.execution_worker_panicked",
            Defect,
            "Provider session denial: execution worker panicked.",
        ),
        Self::ExecutionIdentitiesNotCanonical { .. } => description!(
            "query.contracts.provider_session_denial.execution_identities_not_canonical",
            InvalidInput,
            "Provider session denial: execution identities not canonical.",
        ),
        Self::ExecutionUncheckedCustomKernel { .. } => description!(
            "query.contracts.provider_session_denial.execution_unchecked_custom_kernel",
            InvalidInput,
            "Provider session denial: execution unchecked custom kernel.",
        ),
        Self::ActiveSnapshotCapacityExhausted { .. } => description!(
            "query.contracts.provider_session_denial.active_snapshot_capacity_exhausted",
            Exhausted,
            "Provider session denial: active snapshot capacity exhausted.",
        ),
        Self::RetentionCapacityExhausted => description!(
            "query.contracts.provider_session_denial.retention_capacity_exhausted",
            Exhausted,
            "Provider session denial: retention capacity exhausted.",
        ),
        Self::RetentionIdentityExhausted => description!(
            "query.contracts.provider_session_denial.retention_identity_exhausted",
            Exhausted,
            "Provider session denial: retention identity exhausted.",
        ),
        Self::SnapshotIdentityExhausted => description!(
            "query.contracts.provider_session_denial.snapshot_identity_exhausted",
            Exhausted,
            "Provider session denial: snapshot identity exhausted.",
        ),
        Self::CandidateIdentityExhausted => description!(
            "query.contracts.provider_session_denial.candidate_identity_exhausted",
            Exhausted,
            "Provider session denial: candidate identity exhausted.",
        ),
        Self::IndexMaintenanceBudgetExceeded => description!(
            "query.contracts.provider_session_denial.index_maintenance_budget_exceeded",
            Exhausted,
            "Provider session denial: index maintenance budget exceeded.",
        ),
        Self::IndexGenerationIdentityExhausted => description!(
            "query.contracts.provider_session_denial.index_generation_identity_exhausted",
            Exhausted,
            "Provider session denial: index generation identity exhausted.",
        ),
        Self::ReachabilityCapacityExceeded => description!(
            "query.contracts.provider_session_denial.reachability_capacity_exceeded",
            Exhausted,
            "Provider session denial: a declared reachability closure would exceed its declared depth or pairs.",
        ),
        Self::ProviderIdentityMismatch => description!(
            "query.contracts.provider_session_denial.provider_identity_mismatch",
            Conflict,
            "Provider session denial: provider identity mismatch.",
        ),
        Self::SessionProtocolUnsupported => description!(
            "query.contracts.provider_session_denial.session_protocol_unsupported",
            InvalidInput,
            "Provider session denial: session protocol unsupported.",
        ),
        Self::AllocationDenied => description!(
            "query.contracts.provider_session_denial.allocation_denied",
            Exhausted,
            "Provider session denial: allocation denied.",
        ),
        Self::RelationalPreEffect(cause) => cause.report_description(),
        Self::ProviderRejected => description!(
            "query.contracts.provider_session_denial.provider_rejected",
            InvalidInput,
            "Provider session denial: provider rejected.",
        ),
        Self::OutputCorrespondenceMismatch { cause } => description!(
            "query.contracts.provider_session_denial.output_correspondence_mismatch",
            from cause,
            "Provider session denial: output correspondence mismatch.",
        ),
        Self::ProviderPanicked => description!(
            "query.contracts.provider_session_denial.provider_panicked",
            Defect,
            "Provider session denial: provider panicked.",
        ),
        Self::TokenNotMintedForPlan => description!(
            "query.contracts.provider_session_denial.token_not_minted_for_plan",
            InvalidInput,
            "Provider session denial: token not minted for plan.",
        ),
        Self::EmptyPhysicalSessionIdentity => description!(
            "query.contracts.provider_session_denial.empty_physical_session_identity",
            InvalidInput,
            "Provider session denial: empty physical session identity.",
        ),
        Self::SessionIdentityExhausted => description!(
            "query.contracts.provider_session_denial.session_identity_exhausted",
            Exhausted,
            "Provider session denial: session identity exhausted.",
        ),
    }
});

impl std::error::Error for WorthQueryProviderSessionDenialKind {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::RelationalPreEffect(cause) => Some(cause),
            Self::ExecutionResource { denial: cause, .. } => Some(cause),
            Self::OutputCorrespondenceMismatch { cause } => Some(cause),
            Self::ContentInconsistency
            | Self::Content(..)
            | Self::ProjectionContract { .. }
            | Self::HistoricalVisibility { .. }
            | Self::StorageUnavailable(..)
            | Self::ForeignOperationAttempt
            | Self::ForeignExecutionBasis
            | Self::ForeignGraphAuthority
            | Self::StaleIncarnation
            | Self::UndeclaredOperationScope
            | Self::ResourceEnvelopeMismatch
            | Self::ExecutionNestedPatternStopped { .. }
            | Self::ExecutionWorkerPanicked { .. }
            | Self::ExecutionIdentitiesNotCanonical { .. }
            | Self::ExecutionUncheckedCustomKernel { .. }
            | Self::ActiveSnapshotCapacityExhausted { .. }
            | Self::RetentionCapacityExhausted
            | Self::RetentionIdentityExhausted
            | Self::SnapshotIdentityExhausted
            | Self::CandidateIdentityExhausted
            | Self::IndexMaintenanceBudgetExceeded
            | Self::IndexGenerationIdentityExhausted
            | Self::ReachabilityCapacityExceeded
            | Self::ProviderIdentityMismatch
            | Self::SessionProtocolUnsupported
            | Self::AllocationDenied
            | Self::ProviderRejected
            | Self::ProviderPanicked
            | Self::TokenNotMintedForPlan
            | Self::EmptyPhysicalSessionIdentity
            | Self::SessionIdentityExhausted => None,
        }
    }
}
