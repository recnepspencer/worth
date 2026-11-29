use worth_query_installation::facade::WorthQueryDomainHandleDenialKind;

use super::WorthQueryExecutionResourceAdmissionCounters;

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum WorthQueryExecutionResourceAdmissionDenialKind {
    RuntimeAuthority(WorthQueryDomainHandleDenialKind),
    ResourceContract,
    DifferentProviderRequired,
    DifferentAccessProductRequired,
    DifferentAllocatorRequired,
    ExecutionBoundaryUnsupported,
    ExecutionModeUnsupported,
    CancellationSafePointUnsupported,
    DegradationPostureUnsupported,
    PartialEffectPostureUnsupported,
    YieldedStatePostureUnsupported,
    RetainedProgressPostureUnsupported,
    AsyncExecutionRequired,
    Backpressured,
    ResourceCeilingExceeded,
    ForeignExecutionRuntime,
    ResourcePlanAuthorityMismatch,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorthQueryExecutionResourceAdmissionDenial {
    kind: WorthQueryExecutionResourceAdmissionDenialKind,
    detail: String,
    counters: WorthQueryExecutionResourceAdmissionCounters,
}

impl WorthQueryExecutionResourceAdmissionDenial {
    pub fn new(
        kind: WorthQueryExecutionResourceAdmissionDenialKind,
        detail: impl Into<String>,
        counters: WorthQueryExecutionResourceAdmissionCounters,
    ) -> Self {
        Self {
            kind,
            detail: detail.into(),
            counters,
        }
    }

    pub fn kind(&self) -> &WorthQueryExecutionResourceAdmissionDenialKind {
        &self.kind
    }

    pub fn detail(&self) -> &str {
        &self.detail
    }

    pub fn counters(&self) -> WorthQueryExecutionResourceAdmissionCounters {
        self.counters
    }
}

impl worth_execution::ChargedBytes for WorthQueryExecutionResourceAdmissionDenial {
    fn additional_charged_bytes(&self) -> u64 {
        u64::try_from(self.detail.capacity()).unwrap_or(u64::MAX)
    }
}

crate::query_denial_report!(WorthQueryExecutionResourceAdmissionDenial, _denial => crate::query_denial_description!("query.admission.execution_resource_admission", InvalidInput, "Execution resource admission denied."));

impl std::error::Error for WorthQueryExecutionResourceAdmissionDenial {}
