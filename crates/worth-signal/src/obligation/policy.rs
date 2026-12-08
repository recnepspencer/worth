//! Identities and the four policies an obligation is declared with.

use std::num::NonZeroU32;

use crate::time::{Tick, TickSpan};

/// An obligation in an [`ObligationTable`](crate::ObligationTable).
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct ObligationId(u64);

impl ObligationId {
    pub const fn new(raw: u64) -> Self {
        Self(raw)
    }

    pub const fn get(self) -> u64 {
        self.0
    }
}

/// Something waiting on an obligation's result.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct WaiterId(u64);

impl WaiterId {
    pub const fn new(raw: u64) -> Self {
        Self(raw)
    }

    pub const fn get(self) -> u64 {
        self.0
    }
}

/// One attempt at an obligation. Each start takes a new, larger id that is
/// never reused, so the settlement of an attempt the obligation has moved
/// past is recognised and refused even if a later attempt is running.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct AttemptId(u64);

impl AttemptId {
    pub const fn new(raw: u64) -> Self {
        Self(raw)
    }

    pub const fn get(self) -> u64 {
        self.0
    }
}

/// The wait before each retry.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Backoff {
    Fixed(TickSpan),
    /// `initial`, doubling after each failure, never above `cap`.
    Exponential {
        initial: TickSpan,
        cap: TickSpan,
    },
}

impl Backoff {
    /// When the try after failed try number `failed` (from 1) starts.
    pub(crate) fn retry_at(self, failed: u32, now: Tick) -> Tick {
        let wait = match self {
            Self::Fixed(span) => span,
            Self::Exponential { initial, cap } => {
                let doubled = initial.times(1u64 << failed.saturating_sub(1).min(63));
                doubled.min(cap.max(initial))
            }
        };
        now.after(wait)
    }
}

// v2-guard: plain-data
/// How many tries an obligation gets, and the wait between them.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RetryPolicy {
    pub max_attempts: NonZeroU32,
    pub backoff: Backoff,
}

/// What an invalidation does to a running attempt.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Supersede {
    /// Abort it and start over on the new inputs at once.
    #[default]
    Restart,
    /// Let it finish, publish its result as stale, then start over.
    AfterCurrent,
}

// v2-guard: plain-data
/// The four policies of one obligation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AsyncPolicy {
    pub retry: RetryPolicy,
    /// How long one attempt may run before it counts as failed.
    pub timeout: Option<TickSpan>,
    pub supersede: Supersede,
    /// How long after an invalidation the last good value may still be
    /// served while a new one is fetched.
    pub stale_while_revalidate: Option<TickSpan>,
}

impl AsyncPolicy {
    /// One try, no timeout, restart on invalidation, never serve stale.
    pub const fn once() -> Self {
        Self {
            retry: RetryPolicy {
                max_attempts: NonZeroU32::MIN,
                backoff: Backoff::Fixed(TickSpan::ONE),
            },
            timeout: None,
            supersede: Supersede::Restart,
            stale_while_revalidate: None,
        }
    }
}
