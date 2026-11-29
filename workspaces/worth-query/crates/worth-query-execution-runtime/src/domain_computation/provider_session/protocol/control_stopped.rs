use super::{WorthQueryProviderSessionProtocolCounters, WorthQueryProviderSessionProtocolStage};

pub use worth_query_execution_contracts::facade::WorthQueryProviderSessionControlStopKind;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorthQueryProviderSessionCommitControlStopped {
    kind: WorthQueryProviderSessionControlStopKind,
    stage: WorthQueryProviderSessionProtocolStage,
    detail: String,
    counters: WorthQueryProviderSessionProtocolCounters,
    execution_preparation: bool,
}

impl WorthQueryProviderSessionCommitControlStopped {
    pub fn new(kind: WorthQueryProviderSessionControlStopKind, detail: impl Into<String>) -> Self {
        Self {
            kind,
            stage: WorthQueryProviderSessionProtocolStage::Commit,
            detail: detail.into(),
            counters: WorthQueryProviderSessionProtocolCounters::default(),
            execution_preparation: false,
        }
    }

    pub fn execution_preparation(
        kind: WorthQueryProviderSessionControlStopKind,
        detail: impl Into<String>,
    ) -> Self {
        Self {
            execution_preparation: true,
            ..Self::new(kind, detail)
        }
    }

    pub const fn is_execution_preparation(&self) -> bool {
        self.execution_preparation
    }

    pub const fn kind(&self) -> WorthQueryProviderSessionControlStopKind {
        self.kind
    }

    pub const fn stage(&self) -> WorthQueryProviderSessionProtocolStage {
        self.stage
    }

    pub fn detail(&self) -> &str {
        &self.detail
    }

    pub const fn counters(&self) -> WorthQueryProviderSessionProtocolCounters {
        self.counters
    }

    pub fn at_stage(
        mut self,
        stage: WorthQueryProviderSessionProtocolStage,
        counters: WorthQueryProviderSessionProtocolCounters,
    ) -> Self {
        self.stage = stage;
        self.counters = counters;
        self
    }
}

mod court_doors_for_test;

worth_query_admission::query_denial_report!(WorthQueryProviderSessionCommitControlStopped, _denial => worth_query_admission::query_denial_description!("query.runtime.provider_session_commit_control_stopped", Unavailable, "Provider session commit control stopped denied."));

impl std::error::Error for WorthQueryProviderSessionCommitControlStopped {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.kind)
    }
}
