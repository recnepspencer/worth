use std::sync::Arc;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryGraphProviderStepDenialKind {
    WorkBudgetExceeded,
    UnexpectedEffect,
    EffectPostureDenied,
    UnexpectedProjection,
    MissingProjectionChunk,
    MultipleProjectionChunks,
    ChunkWidthExceeded,
    ScratchBudgetExceeded,
    RetainedBudgetExceeded,
    MemoryAllocationFailed,
    ForeignRetainedMemory,
    MultipleExecutionAdmissions,
    ForeignExecutionAdmission,
    ArtifactAdmissionDenied,
    MultipleCheckpoints,
    NoProgress,
    ProviderFailureLatched,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorthQueryGraphProviderStepDenial {
    kind: WorthQueryGraphProviderStepDenialKind,
    detail: Arc<str>,
    allocation: Option<std::collections::TryReserveError>,
}

impl WorthQueryGraphProviderStepDenial {
    pub(super) fn new(
        kind: WorthQueryGraphProviderStepDenialKind,
        detail: impl Into<Arc<str>>,
    ) -> Self {
        Self {
            kind,
            detail: detail.into(),
            allocation: None,
        }
    }

    pub(super) fn allocation_failed(
        detail: &'static str,
        cause: std::collections::TryReserveError,
    ) -> Self {
        let mut denial = Self::new(
            WorthQueryGraphProviderStepDenialKind::MemoryAllocationFailed,
            detail,
        );
        denial.allocation = Some(cause);
        denial
    }

    pub const fn kind(&self) -> WorthQueryGraphProviderStepDenialKind {
        self.kind
    }

    pub fn detail(&self) -> &str {
        &self.detail
    }
}

worth_query_admission::query_denial_report!(WorthQueryGraphProviderStepDenial, denial => {
    use worth_query_admission::query_denial_description as describe;
    use WorthQueryGraphProviderStepDenialKind as Kind;
    match denial.kind() {
        Kind::WorkBudgetExceeded | Kind::ScratchBudgetExceeded | Kind::RetainedBudgetExceeded | Kind::MemoryAllocationFailed =>
            describe!("query.runtime.graph_provider_step", Exhausted, "The graph provider step exceeded a resource limit."),
        Kind::ForeignRetainedMemory | Kind::ForeignExecutionAdmission =>
            describe!("query.runtime.graph_provider_step", Conflict, "Graph provider step authority did not match."),
        Kind::ProviderFailureLatched | Kind::UnexpectedEffect | Kind::UnexpectedProjection | Kind::MissingProjectionChunk
        | Kind::MultipleProjectionChunks | Kind::ChunkWidthExceeded | Kind::MultipleExecutionAdmissions
        | Kind::MultipleCheckpoints | Kind::NoProgress =>
            describe!("query.runtime.graph_provider_step", Defect, "The graph provider step violated its protocol."),
        Kind::EffectPostureDenied | Kind::ArtifactAdmissionDenied =>
            describe!("query.runtime.graph_provider_step", InvalidInput, "The graph provider step exceeded its admitted capabilities."),
    }
});

impl std::error::Error for WorthQueryGraphProviderStepDenial {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        self.allocation
            .as_ref()
            .map(|cause| cause as &dyn std::error::Error)
    }
}
