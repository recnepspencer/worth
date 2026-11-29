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

worth_query_admission::query_denial_report!(WorthQueryGraphProviderStepDenial, _denial => worth_query_admission::query_denial_description!("query.runtime.graph_provider_step", InvalidInput, "Graph provider step denied."));

impl std::error::Error for WorthQueryGraphProviderStepDenial {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        self.allocation
            .as_ref()
            .map(|cause| cause as &dyn std::error::Error)
    }
}
