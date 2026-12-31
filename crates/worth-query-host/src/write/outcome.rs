//! How a call to the write path may repeat ([`Repeat`]) and what it met
//! ([`Acted`]): a fresh run commits anew on every call; a keyed run
//! commits at most once per idempotency key and answers a retry from the
//! first run's receipt. Either may leave its outcome to recovery.

use worth_id::Stamp;
use worth_relational::EffectRecord;
use worth_value::Timestamp;

use super::RunKey;
use crate::Error;

/// How a write through [`Session::act`](crate::Session::act) may repeat.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Repeat {
    /// Commits anew on every call: a caller retrying a call whose outcome
    /// it never learned may commit twice. For callers that never retry,
    /// or whose writes are idempotent by construction.
    Fresh,
    /// Commits at most once per branch and `key`. A retry must match
    /// the principal, action, subject and `request` (the caller's digest
    /// of the application inputs).
    Keyed { key: RunKey, request: [u8; 32] },
}

pub use super::act::Committed;

/// The result of a latest or reviewed action.
#[derive(Debug)]
pub enum Acted<R> {
    /// This call ran the write and committed it.
    Executed(R, Committed),
    /// An earlier keyed run of the same principal and request committed;
    /// its receipt row carries `stamp`. `effects` are the effects that
    /// run sent, each in its live ledger state.
    Replayed {
        stamp: Stamp,
        issued: Timestamp,
        effects: Vec<EffectRecord>,
    },
    /// A keyed run of the same key is executing now in this home.
    InFlight,
    /// The principal, action, subject or request differs from the original.
    Conflict,
    /// No part of the outcome can be disclosed. Terminal even for a fresh run.
    Withheld,
    /// The commit reached the WAL but its outcome is left to recovery.
    Indeterminate(Error),
}

impl<R> Acted<R> {
    // Keep the uncertainty when executed() drops the Acted discriminant.
    pub(super) fn indeterminate(cause: worth_relational::Error) -> Self {
        Self::Indeterminate(worth_relational::Error::OutcomeUnknown(Box::new(cause)).into())
    }

    /// The write's answer and commit when this call ran it. An outcome
    /// left to recovery returns [`worth_relational::Error::OutcomeUnknown`].
    /// A keyed outcome that ran nothing returns [`Error::NotExecuted`].
    pub fn executed(self) -> Result<(R, Committed), Error> {
        match self {
            Self::Executed(answer, committed) => Ok((answer, committed)),
            Self::Withheld => Err(Error::release_unavailable()),
            Self::Indeterminate(error) => Err(error),
            Self::Replayed { .. } => Err(worth_query_runtime::error_from_inner(
                worth_query_runtime::ErrorInner::NotExecuted {
                    outcome: "replayed",
                },
            )),
            Self::InFlight => Err(worth_query_runtime::error_from_inner(
                worth_query_runtime::ErrorInner::NotExecuted {
                    outcome: "in flight",
                },
            )),
            Self::Conflict => Err(worth_query_runtime::error_from_inner(
                worth_query_runtime::ErrorInner::NotExecuted {
                    outcome: "conflict",
                },
            )),
        }
    }
}
