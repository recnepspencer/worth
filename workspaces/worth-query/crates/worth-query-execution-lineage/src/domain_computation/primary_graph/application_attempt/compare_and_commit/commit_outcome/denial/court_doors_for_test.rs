//! Sealed test doors over this module's private members.
use super::*;
use worth_query_execution_contracts::facade::WorthQueryApplicationCommitDenialStage;

impl WorthQueryApplicationCommitDenial {
    #[doc(hidden)]
    pub fn provider_rejected_with_detail_for_test(
        stage: WorthQueryApplicationCommitDenialStage,
        detail: impl Into<std::sync::Arc<str>>,
    ) -> Self {
        Self::provider_rejected_with_detail(stage, detail)
    }
}
