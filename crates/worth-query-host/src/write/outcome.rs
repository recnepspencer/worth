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
    UnbornQuestionSubject(worth_id::EntityId),
    Failed(Error),
}
impl From<Error> for Refused {
    fn from(error: Error) -> Self {
        let inner = error_inner(&error);
        if let ErrorInner::UnbornQuestionSubject(id) = inner {
            Self::UnbornQuestionSubject(*id)
        } else if matches!(inner, ErrorInner::IdempotencyUnknown { .. }) {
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
            Refused::UnbornQuestionSubject(id) => ErrorInner::UnbornQuestionSubject(id),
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
        self.inspect(|e| std::fmt::Display::fmt(e, f))
    }
}
impl std::error::Error for Refused {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        if let Self::Failed(e) = self {
            Some(e)
        } else {
            None
        }
    }
}
impl Refused {
    fn inspect<T>(&self, read: impl FnOnce(&Error) -> T) -> T {
        match self {
            Self::Failed(error) => read(error),
            Self::UnbornQuestionSubject(id) => {
                read(&error_from_inner(ErrorInner::UnbornQuestionSubject(*id)))
            }
            Self::InFlight => read(&error_from_inner(ErrorInner::InFlight)),
            Self::IdempotencyConflict {} => {
                read(&error_from_inner(ErrorInner::IdempotencyConflict))
            }
            Self::IdempotencyExpired => read(&error_from_inner(ErrorInner::IdempotencyUnknown {
                reason: IdempotencyUnknownReason::RetentionExpired,
            })),
        }
    }
    pub fn invariant(&self) -> Option<&worth_query_runtime::Violation> {
        if let Self::Failed(error) = self {
            error.invariant()
        } else {
            None
        }
    }
    pub fn category(&self) -> worth_query_runtime::ErrorKind {
        self.inspect(Error::category)
    }
    pub fn code(&self) -> &'static str {
        self.inspect(Error::code)
    }
    pub fn not_found(&self) -> Option<worth_id::EntityId> {
        self.inspect(Error::not_found)
    }
    pub fn step_up_subject(&self) -> Option<worth_id::EntityId> {
        self.inspect(Error::step_up_subject)
    }
    pub fn kind(&self) -> worth_id::RefusalKind {
        self.inspect(Error::kind)
    }
    pub fn spec(&self) -> worth_id::ErrorSpec {
        self.inspect(Error::spec)
    }
    pub fn head_moved_branch(&self) -> Option<worth_id::BranchId> {
        self.inspect(Error::head_moved_branch)
    }
    pub fn is_fatal(&self) -> bool {
        self.inspect(Error::is_fatal)
    }
    pub fn is_conflict(&self) -> bool {
        self.inspect(Error::is_conflict)
    }
    pub fn is_lost_race(&self) -> bool {
        self.inspect(Error::is_lost_race)
    }
    pub fn is_retryable(&self) -> bool {
        self.inspect(Error::is_retryable)
    }
}
