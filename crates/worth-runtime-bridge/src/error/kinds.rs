use super::typed::BridgeTypedError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BridgeBuildErrorKind {
    MissingRelationalSource,
    MissingSignalSink,
    MissingMappingRegistrations,
    MissingSourceAdapter,
    DuplicateMappingRegistration,
    AmbiguousMappingRegistration,
    DuplicateAspectRegistration,
    AmbiguousAspectRegistration,
    DuplicateSourceDeclaration,
    AmbiguousSourceDeclaration,
    SourceCapabilityMismatch,
    BuilderConfigurationConflict,
    InvalidFineGrainedWideningPolicy,
    AmbiguousSemanticDependencyRegistration,
    MixedSemanticCorrespondenceSignalGraphs,
}

pub type BridgeBuildError = BridgeTypedError<BridgeBuildErrorKind>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BridgeRouteErrorKind {
    UnsupportedProducerEnvelope,
    MissingMappingRegistration,
    AmbiguousSliceMappingRegistration,
    UnsupportedTruthPatchScope,
    UnsupportedTruthDeltaSurface,
    UnsupportedSubscriptionSlice,
    InconsistentNormalizedSurfaceDigest,
    InvalidAuthoritativePatchSemantics,
    UnsupportedAuthoritativePatchPrecision,
    SliceReadPacketConstructionFailure,
    InvalidLoweringContract,
}

pub type BridgeRouteError = BridgeTypedError<BridgeRouteErrorKind>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BridgeDeliveryErrorKind {
    ExecutionDenied(super::BridgeExecutionDenial),
    SourceContractMismatch,
    InvalidWideningAdmission,
    HistoricalPolicyRejected,
    HistoricalTruthViewUnavailable(crate::adapter::RelationalBridgeSourceError),
    MissingBranchHeadSource,
    HistoricalBranchMismatch,
    HistoricalCommitMismatch,
    HistoricalSelectorMissingCommit,
    SnapshotAcquisitionFailure(crate::adapter::RelationalBridgeSourceError),
    SnapshotReadFailure(crate::snapshot::BridgeSnapshotReadError),
    SnapshotReadContractViolation(crate::snapshot::BridgeSnapshotReadError),
    SnapshotIdentityMismatch,
    SignalSinkRejection(crate::adapter::SignalBridgeSinkErrorKind),
}

pub type BridgeDeliveryError = BridgeTypedError<BridgeDeliveryErrorKind>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BridgeReplayErrorKind {
    ObservationRead(worth_relational::facade::change_source::RelationalObservationReadDenial),
    CanonicalArtifactCoherenceFailure,
    HistoricalEvaluationDeclarationMismatch,
    HistoricalEvaluationPolicyMismatch,
    HistoricalEvaluationAuthorityMismatch,
}

pub type BridgeReplayError = BridgeTypedError<BridgeReplayErrorKind>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BridgeWritebackErrorKind {
    WritebackNotRequested,
    PolicyRejected,
    FamilyBindingMismatch,
    StrategyDescriptorMismatch,
    IdempotenceBasisMismatch,
    StaleTruthBasis,
    InvariantRejected,
    StrategyFailed,
    StrategyPanicked,
    AuthorityDenied,
    PreviewWritebackRejected,
}

pub type BridgeWritebackError = BridgeTypedError<BridgeWritebackErrorKind>;

#[cfg(test)]
#[path = "kinds_inline_type_budget.rs"]
pub(crate) mod inline_type_budget;
