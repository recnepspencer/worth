//! Retry policy and typed action refusals.
use super::IdempotencyKey;
use crate::Error;
use worth_query_runtime::{error_from_inner, error_inner, ErrorInner, IdempotencyUnknownReason};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Repeat {
    Fresh,
    Keyed {
        key: IdempotencyKey,
        intent: [u8; 32],
        request: [u8; 32],
    },
}

/// A refused action never substitutes a default identity for an unknown outcome.
#[derive(Debug, Clone)]
pub enum Refused {
    IdempotencyConflict {},
    IdempotencyExpired,
    InFlight,
    Failed(Error),
}
impl From<Error> for Refused {
    fn from(error: Error) -> Self {
        let inner = error_inner(&error);
        if matches!(inner, ErrorInner::IdempotencyUnknown { .. }) {
            Self::IdempotencyExpired
        } else if matches!(inner, ErrorInner::IdempotencyConflict) {
            Self::IdempotencyConflict {}
        } else if matches!(inner, ErrorInner::InFlight) {
            Self::InFlight
        } else {
            Self::Failed(error)
        }
    }
}
impl From<Refused> for Error {
    fn from(value: Refused) -> Self {
        error_from_inner(match value {
            Refused::Failed(e) => return e,
            Refused::IdempotencyExpired => ErrorInner::IdempotencyUnknown {
                reason: IdempotencyUnknownReason::RetentionExpired,
            },
            Refused::IdempotencyConflict {} => ErrorInner::IdempotencyConflict,
            Refused::InFlight => ErrorInner::InFlight,
        })
    }
}
impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        Error::from(self.clone()).fmt(f)
    }
}
impl std::error::Error for Refused {}
impl Refused {
    pub fn invariant(&self) -> Option<&worth_query_runtime::Violation> {
        if let Self::Failed(error) = self {
            error.invariant()
        } else {
            None
        }
    }
    pub fn category(&self) -> worth_query_runtime::ErrorKind {
        Error::from(self.clone()).category()
    }
    pub fn code(&self) -> &'static str {
        Error::from(self.clone()).code()
    }
    pub fn not_found(&self) -> Option<worth_id::EntityId> {
        Error::from(self.clone()).not_found()
    }
    pub fn step_up_subject(&self) -> Option<worth_id::EntityId> {
        Error::from(self.clone()).step_up_subject()
    }
    pub fn kind(&self) -> worth_id::RefusalKind {
        Error::from(self.clone()).kind()
    }
    pub fn spec(&self) -> worth_id::ErrorSpec {
        Error::from(self.clone()).spec()
    }
    pub fn head_moved_branch(&self) -> Option<worth_id::BranchId> {
        Error::from(self.clone()).head_moved_branch()
    }
    pub fn is_fatal(&self) -> bool {
        Error::from(self.clone()).is_fatal()
    }
    pub fn is_conflict(&self) -> bool {
        Error::from(self.clone()).is_conflict()
    }
    pub fn is_lost_race(&self) -> bool {
        Error::from(self.clone()).is_lost_race()
    }
    pub fn is_retryable(&self) -> bool {
        Error::from(self.clone()).is_retryable()
    }
}
