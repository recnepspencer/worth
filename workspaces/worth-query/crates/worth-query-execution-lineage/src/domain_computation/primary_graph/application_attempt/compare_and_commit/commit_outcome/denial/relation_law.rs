//! The same original law fields survive either candidate refusal path.
use super::{denial_cause::DenialCause, WorthQueryApplicationCommitDenial};
use crate::domain_computation::InvariantViolationFields;

impl WorthQueryApplicationCommitDenial {
    /// The native relation law and original endpoint identities, when present.
    /// The failed candidate is never evaluated again to recover this evidence.
    pub fn relation_law(&self) -> Option<&InvariantViolationFields> {
        self.invariant_violation_fields()
            .filter(|fields| worth_query_execution_contracts::facade::is_relation_law(fields))
    }

    /// The owned-relation law this commit broke, with the owner and key or the
    /// child and blocking relation it names.
    pub fn owned_relation(
        &self,
    ) -> Option<crate::domain_computation::primary_graph::WorthQueryOwnedRelationRefusal> {
        let error = match self.cause.as_deref()? {
            DenialCause::InvariantExecution(failure) => failure.relational_commit_error()?,
            DenialCause::ProviderSession(failure) => failure.native_preparation_error()?,
            _ => return None,
        };
        crate::domain_computation::primary_graph::WorthQueryOwnedRelationRefusal::from_commit(error)
    }

    /// Borrow all structured invariant evidence carried by the commit refusal.
    pub fn invariant_violation_fields(&self) -> Option<&InvariantViolationFields> {
        match self.cause.as_deref()? {
            DenialCause::InvariantExecution(failure) => failure.invariant_violation_fields(),
            DenialCause::ProviderSession(failure) => failure
                .native_preparation_error()?
                .invariant_violation_fields(),
            _ => None,
        }
    }
}
