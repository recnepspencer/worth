use super::{WorthQueryApplicationCommitDenial, WorthQueryApplicationCommitDenialKind};
use worth_query_execution_contracts::facade::WorthQueryApplicationCommitDenialStage;

impl WorthQueryApplicationCommitDenial {
    #[doc(hidden)]
    pub fn staged_blob_unavailable() -> Self {
        Self {
            kind: WorthQueryApplicationCommitDenialKind::StagedBlobUnavailable,
            stage: WorthQueryApplicationCommitDenialStage::ProposalBinding,
            detail: None,
            cause: None,
        }
    }
}
