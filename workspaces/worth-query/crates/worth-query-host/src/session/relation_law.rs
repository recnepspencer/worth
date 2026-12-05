//! Preserve Native relation-law evidence through borrowed, owned and background calls.

use worth_query_execution::facade::primary_graph::{
    InvariantViolationFields, WorthQueryApplicationCommitOutcome, WorthQueryApplicationUncommitted,
};

use crate::background::pending::WorthQueryBackgroundDenial;

use super::{WorthQueryOwnedSessionDenial, WorthQuerySessionRunDenial};

impl<DomainDenial> WorthQuerySessionRunDenial<DomainDenial> {
    /// The original relation invariant violation, if this attempt reached that boundary.
    pub fn relation_law(&self) -> Option<&InvariantViolationFields> {
        let Self::Uncommitted(uncommitted) = self else {
            return None;
        };
        match uncommitted.as_ref() {
            WorthQueryApplicationUncommitted::Denied(cause) => cause.relation_law(),
            WorthQueryApplicationUncommitted::CleanupRequired(cleanup) => {
                let mut outcome = cleanup.outcome();
                loop {
                    match outcome {
                        WorthQueryApplicationCommitOutcome::Denied(cause) => {
                            return cause.relation_law()
                        }
                        WorthQueryApplicationCommitOutcome::CleanupRequired(cleanup) => {
                            outcome = cleanup.outcome();
                        }
                        _ => return None,
                    }
                }
            }
            _ => None,
        }
    }
}

impl<DomainDenial> WorthQueryOwnedSessionDenial<WorthQuerySessionRunDenial<DomainDenial>> {
    pub fn relation_law(&self) -> Option<&InvariantViolationFields> {
        match self {
            Self::Denied(cause) => cause.relation_law(),
            Self::HomeClosed => None,
        }
    }
}

impl<DomainDenial> WorthQueryBackgroundDenial<WorthQuerySessionRunDenial<DomainDenial>> {
    pub fn relation_law(&self) -> Option<&InvariantViolationFields> {
        match self {
            Self::Denied(cause) => cause.relation_law(),
            _ => None,
        }
    }
}
