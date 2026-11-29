use super::super::WorthQueryApplicationQueryAdmissionDenial;
use crate::domain_computation::primary_graph::WorthQueryOperationAuthorizationDenial;

/// Stops retain the existing authorization/query cause and disclose no protected counts.
#[derive(Debug)]
pub enum WorthQueryApplicationHistoryDenial {
    Query(WorthQueryApplicationQueryAdmissionDenial),
    Read(super::super::WorthQueryApplicationOneShotDenial),
    Authorization(WorthQueryOperationAuthorizationDenial),
    SubjectMismatch,
    MetadataDisclosureRefused,
    CaptureLimitExceeded,
    StorageLimitExceeded,
    SizeOverflow,
    Native(worth_relational::facade::history::RelationalRecordHistoryDenial),
    World(worth_runtime_world::facade::ProductExactHistoryDenial),
    OccurrenceReference(
        Box<
            worth_runtime_world::facade::RuntimeWorldServiceDenial<
                worth_runtime_world::facade::WorldDurableMediumDenial,
            >,
        >,
    ),
    Principal(crate::domain_computation::primary_graph::WorthQueryPrincipalResolutionDenial),
    Scope(crate::domain_computation::primary_graph::WorthQueryEntityResolutionDenial),
    Selection(crate::basis::WorthQueryProductBranchAdmissionDenial),
    InvalidContinuation,
    BasisReleaseFailed,
    Request(worth_execution::WorkCeilingDenial),
    Allocation(worth_execution::ExecutionAllocationDenial),
}

impl WorthQueryApplicationHistoryDenial {
    /// Whether the World history walk reached commits whose history was
    /// retired: the record existed earlier, but the steps before the gap are
    /// no longer kept. Every other stop (work, deadline, capacity, branch,
    /// continuation, policy) answers `false`.
    pub const fn is_retired_history_gap(&self) -> bool {
        matches!(
            self,
            Self::World(worth_runtime_world::facade::ProductExactHistoryDenial::History(
                worth_runtime_world::facade::CompositeAncestorSelectionDenial::RetiredHistoryGap
            ))
        )
    }
}

impl From<super::super::WorthQueryApplicationOneShotDenial> for WorthQueryApplicationHistoryDenial {
    fn from(cause: super::super::WorthQueryApplicationOneShotDenial) -> Self {
        Self::Read(cause)
    }
}

impl From<super::super::authorized_read::WorthQueryAuthorizedApplicationReadDenial>
    for WorthQueryApplicationHistoryDenial
{
    fn from(
        cause: super::super::authorized_read::WorthQueryAuthorizedApplicationReadDenial,
    ) -> Self {
        Self::Read(super::super::one_shot::map_authorized_read_denial(
            cause, "history",
        ))
    }
}

impl From<worth_execution::ExecutionRequestArrayDenial> for WorthQueryApplicationHistoryDenial {
    fn from(cause: worth_execution::ExecutionRequestArrayDenial) -> Self {
        match cause {
            worth_execution::ExecutionRequestArrayDenial::Request(cause) => Self::Request(cause),
            worth_execution::ExecutionRequestArrayDenial::Allocation(cause) => {
                Self::Allocation(cause)
            }
        }
    }
}
#[cfg(test)]
#[path = "denial_inline_type_budget.rs"]
pub(crate) mod inline_type_budget;

worth_query_admission::query_denial_report!(
    WorthQueryApplicationHistoryDenial, "query.record_history", "The application history read was refused.",
    match {
        Self::Query(cause) => (from cause),
        Self::Read(cause) => (from cause),
        Self::Authorization(cause) => (from cause),
        Self::World(cause) => (from cause),
        Self::OccurrenceReference(cause) => (from cause.as_ref()),
        Self::Principal(cause) => (from cause),
        Self::Scope(cause) => (from cause),
        Self::Selection(cause) => (from cause),
        Self::Request(cause) => (from cause),
        Self::MetadataDisclosureRefused => (Authorization),
        Self::SubjectMismatch | Self::InvalidContinuation => (Defect),
        Self::CaptureLimitExceeded | Self::StorageLimitExceeded | Self::SizeOverflow | Self::Allocation(_) => (Exhausted),
        Self::Native(_) | Self::BasisReleaseFailed => (Unavailable),
    }
);
