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

crate::query_denial_report!(WorthQueryExecutionResourceAdmissionDenial, denial => {
    use crate::query_denial_description as describe;
    use WorthQueryExecutionResourceAdmissionDenialKind as Kind;
    use worth_execution::report::{Disposition, RetryHint};
    match denial.kind() {
        Kind::Backpressured =>
            describe!("query.admission.execution_resource_admission", Unavailable, "Execution resource admission is backpressured.")
                .with_disposition(Disposition::Retry(RetryHint::AfterBackoff)),
        Kind::ResourceCeilingExceeded =>
            describe!("query.admission.execution_resource_admission", Exhausted, "The execution resource ceiling was exceeded."),
        Kind::RuntimeAuthority(WorthQueryDomainHandleDenialKind::DomainNotInstalled) =>
            describe!("query.admission.execution_resource_admission", NotFound, "The execution domain is not installed."),
        Kind::RuntimeAuthority(
            WorthQueryDomainHandleDenialKind::ForeignRuntime
            | WorthQueryDomainHandleDenialKind::StaleInstallationGeneration
            | WorthQueryDomainHandleDenialKind::PackageIdentityChanged,
        )
        | Kind::ForeignExecutionRuntime
        | Kind::ResourcePlanAuthorityMismatch =>
            describe!("query.admission.execution_resource_admission", Conflict, "Execution resource authority did not match."),
        Kind::ResourceContract
        | Kind::DifferentProviderRequired
        | Kind::DifferentAccessProductRequired
        | Kind::DifferentAllocatorRequired
        | Kind::ExecutionBoundaryUnsupported
        | Kind::ExecutionModeUnsupported
        | Kind::CancellationSafePointUnsupported
        | Kind::DegradationPostureUnsupported
        | Kind::PartialEffectPostureUnsupported
        | Kind::YieldedStatePostureUnsupported
        | Kind::RetainedProgressPostureUnsupported
        | Kind::AsyncExecutionRequired =>
            describe!("query.admission.execution_resource_admission", InvalidInput, "The execution resource contract was refused."),
    }
});

impl std::error::Error for WorthQueryExecutionResourceAdmissionDenial {}
