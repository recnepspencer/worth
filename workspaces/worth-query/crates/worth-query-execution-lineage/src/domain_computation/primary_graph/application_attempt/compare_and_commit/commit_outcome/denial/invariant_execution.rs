//! Complete invariant-owner refusal evidence at the application commit boundary.

use super::denial_cause::DenialCause;
use super::{
    WorthQueryApplicationCommitDenial, WorthQueryApplicationCommitDenialKind as CommitKind,
};
use crate::domain_computation::{
    WorthQueryInvariantExecutionDenialKind as Kind, WorthQueryInvariantExecutionFailure,
};
use worth_query_execution_contracts::facade::WorthQueryApplicationCommitDenialStage;

impl WorthQueryApplicationCommitDenial {
    /// The invariant owner's complete refusal, when invariant admission stopped
    /// this commit. Its kind and posture retain capacity bounds and distinguish
    /// exhaustion from an authority or semantic refusal.
    pub fn invariant_execution_failure(&self) -> Option<&WorthQueryInvariantExecutionFailure> {
        match self.cause.as_deref() {
            Some(DenialCause::InvariantExecution(failure)) => Some(failure),
            Some(DenialCause::ProviderSession(failure)) => failure.candidate_support_failure(),
            _ => None,
        }
    }

    pub fn invariant_execution_denied(
        stage: WorthQueryApplicationCommitDenialStage,
        failure: WorthQueryInvariantExecutionFailure,
    ) -> Self {
        let kind = if failure.keyed_entity().is_some() {
            CommitKind::UniqueValueTaken
        } else if matches!(
            failure.relational_commit_error(),
            Some(worth_relational::facade::mvcc::TransactionCommitError::PublicationDenied {
                denial: worth_relational::facade::mvcc::RelationalPublicationDenial::UniqueFieldIndexUnavailable { .. },
                ..
            })
        ) {
            CommitKind::UniqueIndexUnavailable
        } else if failure.custom_invariant_denial().is_some() {
            CommitKind::CustomInvariantDenied
        } else {
            match failure.kind() {
                Kind::RetentionCapacityExhausted => CommitKind::RetentionCapacityExhausted,
                Kind::RetentionIdentityExhausted => CommitKind::RetentionIdentityExhausted,
                Kind::ProductBasisStale => CommitKind::ProductBasisStale,
                Kind::ExecutionDenied(kind) => super::execution::execution_kind(Ok(kind)),
                _ => CommitKind::ProviderRejected,
            }
        };
        Self {
            kind,
            stage,
            detail: Some(failure.detail().into()),
            cause: Some(Box::new(DenialCause::InvariantExecution(failure))),
        }
    }
}

mod court_doors_for_test;
