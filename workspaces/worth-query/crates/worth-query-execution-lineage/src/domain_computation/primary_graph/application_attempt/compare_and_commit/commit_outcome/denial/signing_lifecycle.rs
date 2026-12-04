//! Lifecycle refusals occur before either source or consequence is published.
use super::{WorthQueryApplicationCommitDenial, WorthQueryApplicationCommitDenialKind};
use worth_query_execution_contracts::facade::WorthQueryApplicationCommitDenialStage;
impl WorthQueryApplicationCommitDenial {
    pub fn signing_lifecycle_attempt(
        cause: worth_query_execution_contracts::facade::WorthQueryApplicationAttemptDenial,
    ) -> Self {
        Self {
            kind: WorthQueryApplicationCommitDenialKind::SigningLifecycleObservation {
                kind: cause.kind(),
            },
            stage: WorthQueryApplicationCommitDenialStage::DecisionReadSet,
            detail: None,
            cause: Some(Box::new(
                super::denial_cause::DenialCause::SigningLifecycleAttempt(cause),
            )),
        }
    }
    pub fn signing_lifecycle_observation_failure(
        &self,
    ) -> Option<&worth_query_execution_contracts::facade::WorthQueryApplicationAttemptDenial> {
        match self.cause.as_deref() {
            Some(super::denial_cause::DenialCause::SigningLifecycleAttempt(cause)) => Some(cause),
            _ => None,
        }
    }
    pub fn signing_lifecycle(kind: WorthQueryApplicationCommitDenialKind) -> Self {
        Self {
            kind,
            stage: WorthQueryApplicationCommitDenialStage::ProposalBinding,
            detail: None,
            cause: None,
        }
    }
}
