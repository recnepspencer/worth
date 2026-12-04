//! Complete provider read-set owner evidence at the application commit boundary.

use super::denial_cause::DenialCause;
use super::{
    WorthQueryApplicationCommitDenial, WorthQueryApplicationCommitDenialKind as CommitKind,
};
use crate::domain_computation::{
    WorthQueryDecisionReadSetDenialKind as Kind, WorthQueryDecisionReadSetFailure,
};
use worth_query_execution_contracts::facade::WorthQueryApplicationCommitDenialStage as Stage;

impl WorthQueryApplicationCommitDenial {
    /// Full read-set refusal, including any original physical allocation cause.
    pub fn decision_read_set_failure(&self) -> Option<&WorthQueryDecisionReadSetFailure> {
        match self.cause.as_deref() {
            Some(DenialCause::DecisionReadSet(failure)) => Some(failure),
            _ => None,
        }
    }

    pub fn decision_read_set_denied(failure: WorthQueryDecisionReadSetFailure) -> Self {
        Self::decision_read_set_denied_at(failure, Stage::DecisionReadSet)
    }

    pub fn decision_read_set_denied_at(
        failure: WorthQueryDecisionReadSetFailure,
        stage: Stage,
    ) -> Self {
        let kind = match failure.kind() {
            Kind::ExecutionRequest(kind) => super::execution::execution_kind(Ok(kind)),
            Kind::ActiveSnapshotCapacityExhausted {
                maximum_active_snapshots,
            } => CommitKind::ActiveSnapshotCapacityExhausted {
                maximum_active_snapshots,
            },
            Kind::RetentionCapacityExhausted => CommitKind::RetentionCapacityExhausted,
            Kind::RetentionIdentityExhausted => CommitKind::RetentionIdentityExhausted,
            Kind::SnapshotIdentityExhausted => CommitKind::SnapshotIdentityExhausted,
            _ => CommitKind::ProviderRejected,
        };
        Self {
            kind,
            stage,
            detail: Some(failure.detail().into()),
            cause: Some(Box::new(DenialCause::DecisionReadSet(failure))),
        }
    }
}
