//! Bank kinds for application-query execution lanes.

use worth_query_host::facade::primary_graph::{
    WorthQueryApplicationContinuationDenialKind as QueryContinuation,
    WorthQueryApplicationLiveOpenDenialKind as QueryLive,
    WorthQueryApplicationOneShotDenialKind as QueryOneShot,
    WorthQueryApplicationProjectionDenialKind as QueryProjection,
    WorthQueryProductBranchAdmissionDenial as QueryProductSelection,
};
use worth_query_host::facade::product::WorthQueryProductBranchAdmissionRefusalKind as QueryRefusal;

use crate::{BankAuthorizationDenial, BankAuthorizationDenialKind};

use super::admission::{admission, BankApplicationQueryAdmissionDenialKind};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BankApplicationPreviewSessionDenialKind {
    Cancelled,
    DeadlineExceeded,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BankProductSelectionDenialKind {
    ExpectedDescriptionVersionUnsupported {
        supported: u16,
        actual: u16,
    },
    ExpectedDescriptionNameInvalid,
    ReadExecution(
        Result<
            worth_query_host::facade::primary_graph::WorthQueryProviderSessionDenialKind,
            worth_query_host::facade::primary_graph::WorthQueryProviderSessionControlStopKind,
        >,
    ),
    ForeignPhase,
    ObservationStatePoisoned,
    OwnerUnavailable,
    ForeignOwner,
    RetiredBranch,
    IncarnationChanged,
    StaleIncarnation,
    ObservationRejected,
    ObservationStaleSourceHead,
    ObservationCapacityExhausted,
    CustodyCapacityExhausted,
    ObservationIdentityExhausted,
    ProductActivationUnavailable,
    ProductActivationRefused,
    RelationalBasisUnavailable,
    RelationalSnapshotUnavailable,
    ActiveSnapshotCapacityExhausted {
        maximum_active_snapshots: usize,
    },
    RetentionCapacityExhausted,
    RetentionIdentityExhausted,
    SnapshotIdentityExhausted,
    BridgeSourceUnavailable,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BankApplicationProjectionDenialKind {
    ValueDecode(worth_query_host::facade::primary_graph::WorthQueryValueDecodeDenial),
    FieldNotProjected,
    FieldContractMismatch,
    FieldTypeMismatch,
    FieldOmitted,
    RelationNotProjected,
    RelationContractMismatch,
    RelationCardinalityMismatch,
    RelationOmitted,
    PersistentNamesUnavailable,
    PersistentNameMissing,
    PersistentNameKindMismatch,
    DomainProjectionRejected,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BankApplicationOneShotDenialKind {
    Content(worth_query_host::facade::primary_graph::RelationalContentDenial),
    ExecutionRequest(worth_query_host::facade::primary_graph::WorthQueryProviderSessionDenialKind),
    ForeignPlan,
    StaleInstalledQuery,
    StalePrincipal,
    StaleScope,
    Authorization(BankAuthorizationDenialKind),
    Cancelled,
    DeadlineExceeded,
    BasisUnavailable,
    ActiveSnapshotCapacityExhausted {
        maximum_active_snapshots: usize,
    },
    RetentionCapacityExhausted,
    RetentionIdentityExhausted,
    SnapshotIdentityExhausted,
    SourceIdentityExhausted,
    ExpiredBasis,
    BasisReleaseFailed,
    PredicateIndexUnavailable,
    ResultLimitExceeded,
    CardinalityMismatch,
    TraversalUnavailable,
    ProjectionUnavailable,
    ExpressionContextUnavailable,
    ExpressionContextIncomplete,
    /// The requested inspection has no bound ordinary projection.
    ProjectionInspectionUnavailable,
    /// The observed projection is truncated or has a continuation boundary.
    ProjectionInspectionIncomplete,
    Projection(BankApplicationProjectionDenialKind),
    ResultBufferLimitExceeded,
    WorkLimitExceeded,
    /// Physical custody refused the original source observation allocation.
    SourceObservationAllocation {
        kind: worth_query_host::facade::runtime::ExecutionPhysicalAllocationDenialKind,
        requested_payload_bytes: Option<u64>,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BankApplicationContinuationDenialKind {
    Content(worth_query_host::facade::primary_graph::RelationalContentDenial),
    ExecutionRequest(worth_query_host::facade::primary_graph::WorthQueryProviderSessionDenialKind),
    ForeignPlan,
    StaleInstalledQuery,
    StalePrincipal,
    StaleScope,
    Authorization(BankAuthorizationDenialKind),
    Cancelled,
    DeadlineExceeded,
    BasisUnavailable,
    RetentionCapacityExhausted,
    RetentionIdentityExhausted,
    SnapshotIdentityExhausted,
    ExpiredBasis,
    BasisReleaseFailed,
    PredicateIndexUnavailable,
    ResultLimitExceeded,
    CardinalityMismatch,
    TraversalUnavailable,
    ContinuationIndexUnavailable,
    ContinuationBoundaryRejected,
    ContinuationPageWidthInvalid,
    ContinuationGenerationChanged,
    ProjectionUnavailable,
    Projection(BankApplicationProjectionDenialKind),
    ResultBufferLimitExceeded,
    WorkLimitExceeded,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BankApplicationLiveOpenDenialKind {
    Content(worth_query_host::facade::primary_graph::RelationalContentDenial),
    LiveContractMissing,
    BindingMismatch,
    Admission(BankApplicationQueryAdmissionDenialKind),
    AuthorizationDenied(BankAuthorizationDenialKind),
    ScopeIdentityUnavailable,
    BasisReleaseFailed,
    ProviderVersionUnavailable,
    ForeignAdvancementPhase,
    BridgeBasisRejected,
}

pub(super) fn product_selection(
    kind: QueryProductSelection,
) -> BankProductSelectionDenialKind {
    use BankProductSelectionDenialKind as Bank;
    match kind {
        QueryProductSelection::Stopped(stop) => Bank::ReadExecution(stop),
        QueryProductSelection::BridgeBasis(_) => Bank::BridgeSourceUnavailable,
        QueryProductSelection::Activation(_) => Bank::ProductActivationRefused,
        QueryProductSelection::Refused(kind) => match kind {
            QueryRefusal::ExpectedDescriptionVersionUnsupported { supported, actual } => {
                Bank::ExpectedDescriptionVersionUnsupported { supported, actual }
            }
            QueryRefusal::ExpectedDescriptionNameInvalid => Bank::ExpectedDescriptionNameInvalid,
            QueryRefusal::ForeignPhase => Bank::ForeignPhase,
            QueryRefusal::ObservationStatePoisoned => Bank::ObservationStatePoisoned,
            QueryRefusal::OwnerUnavailable => Bank::OwnerUnavailable,
            QueryRefusal::ForeignOwner => Bank::ForeignOwner,
            QueryRefusal::RetiredBranch => Bank::RetiredBranch,
            QueryRefusal::IncarnationChanged => Bank::IncarnationChanged,
            QueryRefusal::StaleIncarnation => Bank::StaleIncarnation,
            QueryRefusal::ObservationRejected => Bank::ObservationRejected,
            QueryRefusal::ObservationStaleSourceHead => Bank::ObservationStaleSourceHead,
            QueryRefusal::ObservationCapacityExhausted => Bank::ObservationCapacityExhausted,
            QueryRefusal::CustodyCapacityExhausted => Bank::CustodyCapacityExhausted,
            QueryRefusal::ObservationIdentityExhausted => Bank::ObservationIdentityExhausted,
            QueryRefusal::ProductActivationUnavailable => Bank::ProductActivationUnavailable,
            QueryRefusal::ProductActivationRefused(_) => Bank::ProductActivationRefused,
            QueryRefusal::RelationalBasisUnavailable => Bank::RelationalBasisUnavailable,
            QueryRefusal::RelationalSnapshotUnavailable => Bank::RelationalSnapshotUnavailable,
            QueryRefusal::ActiveSnapshotCapacityExhausted {
                maximum_active_snapshots,
            } => Bank::ActiveSnapshotCapacityExhausted {
                maximum_active_snapshots,
            },
            QueryRefusal::RetentionCapacityExhausted => Bank::RetentionCapacityExhausted,
            QueryRefusal::RetentionIdentityExhausted => Bank::RetentionIdentityExhausted,
            QueryRefusal::SnapshotIdentityExhausted => Bank::SnapshotIdentityExhausted,
            QueryRefusal::BridgeSourceUnavailable => Bank::BridgeSourceUnavailable,
        },
    }
}

pub(super) const fn one_shot(kind: QueryOneShot) -> BankApplicationOneShotDenialKind {
    use BankApplicationOneShotDenialKind as Bank;
    match kind {
        QueryOneShot::Content(cause) => Bank::Content(cause),
        QueryOneShot::ExecutionRequest(cause) => Bank::ExecutionRequest(cause),
        QueryOneShot::ForeignPlan => Bank::ForeignPlan,
        QueryOneShot::StaleInstalledQuery => Bank::StaleInstalledQuery,
        QueryOneShot::StalePrincipal => Bank::StalePrincipal,
        QueryOneShot::StaleScope => Bank::StaleScope,
        QueryOneShot::Authorization(kind) => Bank::Authorization(authorization(kind)),
        QueryOneShot::Cancelled => Bank::Cancelled,
        QueryOneShot::DeadlineExceeded => Bank::DeadlineExceeded,
        QueryOneShot::BasisUnavailable => Bank::BasisUnavailable,
        QueryOneShot::ActiveSnapshotCapacityExhausted {
            maximum_active_snapshots,
        } => Bank::ActiveSnapshotCapacityExhausted {
            maximum_active_snapshots,
        },
        QueryOneShot::RetentionCapacityExhausted => Bank::RetentionCapacityExhausted,
        QueryOneShot::RetentionIdentityExhausted => Bank::RetentionIdentityExhausted,
        QueryOneShot::SnapshotIdentityExhausted => Bank::SnapshotIdentityExhausted,
        QueryOneShot::SourceIdentityExhausted => Bank::SourceIdentityExhausted,
        QueryOneShot::ExpiredBasis => Bank::ExpiredBasis,
        QueryOneShot::BasisReleaseFailed => Bank::BasisReleaseFailed,
        QueryOneShot::PredicateIndexUnavailable => Bank::PredicateIndexUnavailable,
        QueryOneShot::ResultLimitExceeded => Bank::ResultLimitExceeded,
        QueryOneShot::CardinalityMismatch => Bank::CardinalityMismatch,
        QueryOneShot::TraversalUnavailable => Bank::TraversalUnavailable,
        QueryOneShot::ProjectionUnavailable => Bank::ProjectionUnavailable,
        QueryOneShot::ExpressionContextUnavailable => Bank::ExpressionContextUnavailable,
        QueryOneShot::ExpressionContextIncomplete => Bank::ExpressionContextIncomplete,
        QueryOneShot::ProjectionInspectionUnavailable => Bank::ProjectionInspectionUnavailable,
        QueryOneShot::ProjectionInspectionIncomplete => Bank::ProjectionInspectionIncomplete,
        QueryOneShot::Projection(kind) => {
            Bank::Projection(BankApplicationProjectionDenialKind::from_query(kind))
        }
        QueryOneShot::ResultBufferLimitExceeded => Bank::ResultBufferLimitExceeded,
        QueryOneShot::WorkLimitExceeded => Bank::WorkLimitExceeded,
        QueryOneShot::SourceObservationAllocation {
            kind,
            requested_payload_bytes,
        } => Bank::SourceObservationAllocation {
            kind,
            requested_payload_bytes,
        },
    }
}

pub(super) const fn continuation(kind: QueryContinuation) -> BankApplicationContinuationDenialKind {
    use BankApplicationContinuationDenialKind as Bank;
    match kind {
        QueryContinuation::Content(cause) => Bank::Content(cause),
        QueryContinuation::ExecutionRequest(cause) => Bank::ExecutionRequest(cause),
        QueryContinuation::ForeignPlan => Bank::ForeignPlan,
        QueryContinuation::StaleInstalledQuery => Bank::StaleInstalledQuery,
        QueryContinuation::StalePrincipal => Bank::StalePrincipal,
        QueryContinuation::StaleScope => Bank::StaleScope,
        QueryContinuation::Authorization(kind) => Bank::Authorization(authorization(kind)),
        QueryContinuation::Cancelled => Bank::Cancelled,
        QueryContinuation::DeadlineExceeded => Bank::DeadlineExceeded,
        QueryContinuation::BasisUnavailable => Bank::BasisUnavailable,
        QueryContinuation::RetentionCapacityExhausted => Bank::RetentionCapacityExhausted,
        QueryContinuation::RetentionIdentityExhausted => Bank::RetentionIdentityExhausted,
        QueryContinuation::SnapshotIdentityExhausted => Bank::SnapshotIdentityExhausted,
        QueryContinuation::ExpiredBasis => Bank::ExpiredBasis,
        QueryContinuation::BasisReleaseFailed => Bank::BasisReleaseFailed,
        QueryContinuation::PredicateIndexUnavailable => Bank::PredicateIndexUnavailable,
        QueryContinuation::ResultLimitExceeded => Bank::ResultLimitExceeded,
        QueryContinuation::CardinalityMismatch => Bank::CardinalityMismatch,
        QueryContinuation::TraversalUnavailable => Bank::TraversalUnavailable,
        QueryContinuation::ContinuationIndexUnavailable => Bank::ContinuationIndexUnavailable,
        QueryContinuation::ContinuationBoundaryRejected => Bank::ContinuationBoundaryRejected,
        QueryContinuation::ContinuationPageWidthInvalid => Bank::ContinuationPageWidthInvalid,
        QueryContinuation::ContinuationGenerationChanged => Bank::ContinuationGenerationChanged,
        QueryContinuation::ProjectionUnavailable => Bank::ProjectionUnavailable,
        QueryContinuation::Projection(kind) => {
            Bank::Projection(BankApplicationProjectionDenialKind::from_query(kind))
        }
        QueryContinuation::ResultBufferLimitExceeded => Bank::ResultBufferLimitExceeded,
        QueryContinuation::WorkLimitExceeded => Bank::WorkLimitExceeded,
    }
}

pub(super) const fn live(kind: QueryLive) -> BankApplicationLiveOpenDenialKind {
    use BankApplicationLiveOpenDenialKind as Bank;
    match kind {
        QueryLive::Content(cause) => Bank::Content(cause),
        QueryLive::LiveContractMissing => Bank::LiveContractMissing,
        QueryLive::BindingMismatch => Bank::BindingMismatch,
        QueryLive::Admission(kind) => Bank::Admission(admission(kind)),
        QueryLive::AuthorizationDenied(kind) => Bank::AuthorizationDenied(authorization(kind)),
        QueryLive::ScopeIdentityUnavailable => Bank::ScopeIdentityUnavailable,
        QueryLive::BasisReleaseFailed => Bank::BasisReleaseFailed,
        QueryLive::ProviderVersionUnavailable => Bank::ProviderVersionUnavailable,
        QueryLive::ForeignAdvancementPhase => Bank::ForeignAdvancementPhase,
        QueryLive::BridgeBasisRejected => Bank::BridgeBasisRejected,
    }
}

impl BankApplicationProjectionDenialKind {
    /// Preserve the original public Query projection refusal for transport adapters.
    pub const fn from_query(kind: QueryProjection) -> Self {
        use BankApplicationProjectionDenialKind as Bank;
        match kind {
            QueryProjection::ValueDecode(cause) => Bank::ValueDecode(cause),
            QueryProjection::FieldNotProjected => Bank::FieldNotProjected,
            QueryProjection::FieldContractMismatch => Bank::FieldContractMismatch,
            QueryProjection::FieldTypeMismatch => Bank::FieldTypeMismatch,
            QueryProjection::FieldOmitted => Bank::FieldOmitted,
            QueryProjection::RelationNotProjected => Bank::RelationNotProjected,
            QueryProjection::RelationContractMismatch => Bank::RelationContractMismatch,
            QueryProjection::RelationCardinalityMismatch => Bank::RelationCardinalityMismatch,
            QueryProjection::RelationOmitted => Bank::RelationOmitted,
            QueryProjection::PersistentNamesUnavailable => Bank::PersistentNamesUnavailable,
            QueryProjection::PersistentNameMissing => Bank::PersistentNameMissing,
            QueryProjection::PersistentNameKindMismatch => Bank::PersistentNameKindMismatch,
            QueryProjection::DomainProjectionRejected => Bank::DomainProjectionRejected,
        }
    }
}

pub(super) const fn authorization(
    kind: worth_query_host::facade::primary_graph::WorthQueryOperationAuthorizationDenialKind,
) -> BankAuthorizationDenialKind {
    BankAuthorizationDenial::from_kind(kind, 0).kind()
}

#[cfg(test)]
#[path = "execution/one_shot_tests.rs"]
mod one_shot_tests;
