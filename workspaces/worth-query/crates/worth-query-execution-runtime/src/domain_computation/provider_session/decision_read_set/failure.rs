//! Typed decision-read refusals and their native physical cause.
use std::sync::Arc;
use worth_execution::{ChargedBytes, ExecutionAllocationDenial};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryDecisionReadSetDenialKind {
    InvalidRequest,
    UndeclaredFamily,
    FamilyKindMismatch,
    DecisionFactsUnsupported,
    InvalidProviderEvidence,
    EvidenceSubstitution,
    IncompleteRequiredFamilies,
    IncompleteRequiredFacts,
    DecisionFactBudgetExceeded,
    FactCountOverflow,
    RequestInterrupted(
        worth_query_admission::facade::authenticated_principal::WorthQueryRequestInterruption,
    ),
    AllocationDenied,
    ExecutionRequest(crate::domain_computation::WorthQueryProviderSessionDenialKind),
    ActiveSnapshotCapacityExhausted {
        maximum_active_snapshots: usize,
    },
    RetentionCapacityExhausted,
    RetentionIdentityExhausted,
    SnapshotIdentityExhausted,
    ProviderRejected,
    ProviderPanicked,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorthQueryDecisionReadSetFailure {
    kind: WorthQueryDecisionReadSetDenialKind,
    detail: Arc<str>,
    allocation: Option<ExecutionAllocationDenial>,
    managed_index:
        Option<crate::domain_computation::primary_graph::WorthQueryManagedIndexWorkDenial>,
    pub native_query_read_stop:
        Option<Arc<worth_relational::facade::runtime::QueryReadExecutionStop>>,
}

impl WorthQueryDecisionReadSetFailure {
    pub fn new(kind: WorthQueryDecisionReadSetDenialKind, detail: impl Into<Arc<str>>) -> Self {
        Self {
            kind,
            detail: detail.into(),
            allocation: None,
            native_query_read_stop: None,
            managed_index: None,
        }
    }

    pub fn kind(&self) -> WorthQueryDecisionReadSetDenialKind {
        self.kind
    }

    pub fn detail(&self) -> &str {
        &self.detail
    }

    /// Preserve the physical owner's original kind and checked byte quote.
    pub fn allocation_denied(denial: ExecutionAllocationDenial) -> Self {
        Self {
            kind: WorthQueryDecisionReadSetDenialKind::AllocationDenied,
            detail: denial.to_string().into(),
            allocation: Some(denial),
            native_query_read_stop: None,
            managed_index: None,
        }
    }

    pub fn with_native_query_read_stop(
        mut self,
        stop: worth_relational::facade::runtime::QueryReadExecutionStop,
    ) -> Self {
        self.native_query_read_stop = Some(Arc::new(stop));
        self
    }

    /// The original native refusal, shared when the read-set failure is cloned.
    pub fn native_query_read_stop(
        &self,
    ) -> Option<&worth_relational::facade::runtime::QueryReadExecutionStop> {
        self.native_query_read_stop.as_deref()
    }

    pub fn with_managed_index_denial(
        mut self,
        cause: crate::domain_computation::primary_graph::WorthQueryManagedIndexWorkDenial,
    ) -> Self {
        self.managed_index = Some(cause);
        self
    }

    /// The original pure provider or controlled refusal during consistency.
    pub fn managed_index_denial(
        &self,
    ) -> Option<&crate::domain_computation::primary_graph::WorthQueryManagedIndexWorkDenial> {
        self.managed_index.as_ref()
    }

    pub fn allocation_denial(&self) -> Option<&ExecutionAllocationDenial> {
        self.allocation.as_ref()
    }
}

impl ChargedBytes for WorthQueryDecisionReadSetFailure {
    fn additional_charged_bytes(&self) -> u64 {
        // Each retained Arc keeps its allocation alive, including both counts.
        // The error's inline fields (including the allocation denial) are
        // already part of the result slot; neither may be charged twice.
        let detail = worth_foundational::allocation_layout::arc_str_bytes(self.detail.len())
            .expect("live detail layout") as u64;
        let native = self.native_query_read_stop.as_ref().map_or(0, |stop| {
            (worth_foundational::allocation_layout::arc_payload_bytes(
                std::alloc::Layout::for_value(stop.as_ref()),
            )
            .expect("live stop layout") as u64)
                .saturating_add(stop.additional_charged_bytes())
        });
        detail
            + native
            + self.allocation.additional_charged_bytes()
            + self.managed_index.additional_charged_bytes()
    }
}

mod court_doors_for_test;

worth_query_admission::query_denial_report!(WorthQueryDecisionReadSetFailure, denial => {
    use WorthQueryDecisionReadSetDenialKind as Kind;
    use worth_query_admission::query_denial_description as describe;

    if let Some(cause) = &denial.managed_index {
        return describe!("query.runtime.decision_read_set", from cause, "The managed index refused a decision read.");
    }
    if let Some(cause) = &denial.allocation
        && let worth_execution::ExecutionAllocationDenialClass::Request(request) = cause.classify()
    {
        return describe!("query.runtime.decision_read_set", from &request, "The execution request refused decision read allocation.");
    }
    match &denial.kind {
        Kind::RequestInterrupted(cause) =>
            describe!("query.runtime.decision_read_set", from cause, "The decision read was interrupted."),
        Kind::ExecutionRequest(cause) =>
            describe!("query.runtime.decision_read_set", from cause, "The execution request refused the decision read."),
        Kind::DecisionFactBudgetExceeded | Kind::FactCountOverflow | Kind::AllocationDenied
        | Kind::ActiveSnapshotCapacityExhausted { .. } | Kind::RetentionCapacityExhausted
        | Kind::RetentionIdentityExhausted | Kind::SnapshotIdentityExhausted =>
            describe!("query.runtime.decision_read_set", Exhausted, "The decision read exceeded an execution limit."),
        Kind::ProviderPanicked | Kind::InvalidProviderEvidence | Kind::EvidenceSubstitution =>
            describe!("query.runtime.decision_read_set", Defect, "Decision read provider execution failed."),
        Kind::InvalidRequest | Kind::UndeclaredFamily | Kind::FamilyKindMismatch =>
            describe!("query.runtime.decision_read_set", InvalidInput, "The decision read request was invalid."),
        Kind::DecisionFactsUnsupported | Kind::IncompleteRequiredFamilies
        | Kind::IncompleteRequiredFacts | Kind::ProviderRejected =>
            describe!("query.runtime.decision_read_set", Unavailable, "Required decision facts were unavailable."),
    }
});

impl std::error::Error for WorthQueryDecisionReadSetFailure {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        use WorthQueryDecisionReadSetDenialKind as Kind;
        self.allocation
            .as_ref()
            .map(|cause| cause as &(dyn std::error::Error + 'static))
            .or_else(|| {
                self.managed_index
                    .as_ref()
                    .map(|cause| cause as &(dyn std::error::Error + 'static))
            })
            .or(match &self.kind {
                Kind::RequestInterrupted(cause) => Some(cause as &dyn std::error::Error),
                Kind::ExecutionRequest(cause) => Some(cause as &dyn std::error::Error),
                _ => None,
            })
    }
}
