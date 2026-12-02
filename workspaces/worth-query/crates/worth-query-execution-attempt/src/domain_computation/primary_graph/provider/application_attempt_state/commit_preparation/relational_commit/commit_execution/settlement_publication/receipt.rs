//! Receipt custody shared by the original publisher and pending cutover.
use super::{CommitResult, WorthQueryCommittedProductPublication};
use std::sync::{Arc, Mutex, PoisonError};

/// Outcome of publishing a settlement-coupled commit.
pub struct WorthQueryPublishedSettlement {
    pub publication: WorthQueryCommittedProductPublication,
    pub committed: Arc<CommitResult>,
}

/// Receipt of this settlement's exact pending cutover, even if a member resumes it.
#[derive(Clone, Default)]
pub struct WorthQuerySettlementCompletion(Arc<Mutex<Option<WorthQueryPublishedSettlement>>>);

impl WorthQuerySettlementCompletion {
    /// Take the original settlement receipt once pending cutover completes.
    pub fn take(&self) -> Option<WorthQueryPublishedSettlement> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).take()
    }

    pub(in crate::domain_computation::primary_graph::provider) fn complete(
        &self,
        result: WorthQueryPublishedSettlement,
    ) {
        let old = self
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .replace(result);
        assert!(old.is_none(), "one settlement publication completes once");
    }
}

impl std::fmt::Debug for WorthQuerySettlementCompletion {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("WorthQuerySettlementCompletion")
            .finish_non_exhaustive()
    }
}
