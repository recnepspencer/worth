//! One obligation's record and its pure transitions.

use std::collections::BTreeSet;

use crate::graph::obligation::policy::{AsyncPolicy, AttemptId, Supersede};
use crate::time::Tick;
use crate::Error;

/// Where an obligation is in its lifecycle.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Phase {
    /// Nothing running, nothing published.
    Idle,
    /// Try number `try_number` (from 1) is running as `attempt`.
    Running {
        attempt: AttemptId,
        try_number: u32,
        deadline: Option<Tick>,
    },
    /// Try number `failed` failed; the next try starts at `retry_at`.
    Backoff { failed: u32, retry_at: Tick },
    /// A result is published.
    Ready,
    /// Every try at the current request failed.
    Failed { tries: u32 },
    /// Nothing runs and nothing current is published: every waiter left
    /// before a result arrived, or the request changed after a failure
    /// while nothing waited. The next waiter starts an attempt.
    Cancelled,
}

/// Settlement observations. Only final demand can issue an attempt.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Event {
    /// The request changed: any result so far is stale.
    Invalidate,
    /// A replacement is waiting for its temporal gate.
    Defer,
    /// The clock moved: timeouts and backoffs may be due.
    Elapse,
}

/// Whether the published result may be served now.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Freshness {
    /// Current.
    Fresh,
    /// Stale but within its revalidation window.
    Stale(Tick),
    Nothing,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Record {
    pub(crate) policy: AsyncPolicy,
    pub(crate) phase: Phase,
    /// The id the next start takes.
    pub(crate) next_attempt: u64,
    pub(crate) waiters: BTreeSet<usize>,
    /// Whether some result was ever published.
    pub(crate) published: bool,
    /// When the published result went stale, if it has.
    pub(crate) stale_since: Option<Tick>,
    /// An invalidation arrived during an attempt allowed to finish.
    pub(crate) rerun: bool,
    /// The next request cannot start until its candidate becomes eligible.
    pub(crate) deferred: bool,
}

impl Record {
    pub(crate) fn new(policy: AsyncPolicy) -> Self {
        Self {
            policy,
            phase: Phase::Idle,
            next_attempt: 0,
            waiters: BTreeSet::new(),
            published: false,
            stale_since: None,
            rerun: false,
            deferred: false,
        }
    }

    /// Evaluate policy before the final reader set is known. A running
    /// attempt can end here, but its replacement cannot start here.
    pub(super) fn step<E>(&self, event: Event, now: Tick) -> Result<Self, Error<E>> {
        let mut next = self.clone();
        match event {
            Event::Invalidate | Event::Defer => next.invalidate(now, event == Event::Defer)?,
            Event::Elapse => next.elapse(now)?,
        }
        Ok(next)
    }

    /// Commit records an outcome only. A serialized rerun becomes a stale
    /// success or a cancelled failure, both eligible for a subsequent start.
    pub(crate) fn complete<E>(
        &self,
        attempt: AttemptId,
        succeeded: bool,
        now: Tick,
    ) -> Result<Self, Error<E>> {
        let Phase::Running {
            attempt: current,
            try_number,
            ..
        } = self.phase
        else {
            return Err(Error::StaleAttempt {
                current: None,
                presented: attempt.get(),
            });
        };
        if current != attempt {
            return Err(Error::StaleAttempt {
                current: Some(current.get()),
                presented: attempt.get(),
            });
        }
        let mut next = self.clone();
        if self.expired(now) {
            next.elapse(now)?;
        } else if succeeded {
            next.published = true;
            next.phase = Phase::Ready;
            if !next.rerun && !next.deferred {
                next.stale_since = None;
            }
            next.rerun = false;
        } else {
            next.fail_try(try_number, now)?;
        }
        Ok(next)
    }

    pub(crate) fn expired(&self, now: Tick) -> bool {
        matches!(self.phase, Phase::Running { deadline: Some(end), .. } if now >= end)
    }

    pub(super) fn running(&self) -> Option<AttemptId> {
        match self.phase {
            Phase::Running { attempt, .. } => Some(attempt),
            Phase::Idle
            | Phase::Backoff { .. }
            | Phase::Ready
            | Phase::Failed { .. }
            | Phase::Cancelled => None,
        }
    }

    /// Whether a waiter is owed a start: nothing is running or scheduled,
    /// nothing current is published, and the current request has not
    /// already failed.
    pub(super) fn needs_start(&self) -> bool {
        if self.deferred {
            return false;
        }
        match self.phase {
            Phase::Idle | Phase::Cancelled => true,
            Phase::Ready => self.stale_since.is_some(),
            Phase::Running { .. } | Phase::Backoff { .. } | Phase::Failed { .. } => false,
        }
    }

    /// Eligibility is independent of the old waiter set. A due retry
    /// retains its try count unless the request itself was invalidated.
    pub(in crate::graph) fn due(&self, now: Tick) -> Option<u32> {
        if let Phase::Backoff { failed, retry_at } = self.phase
            && retry_at <= now
        {
            return Some(failed.saturating_add(1));
        }
        self.needs_start().then_some(1)
    }

    pub(in crate::graph) fn deadline<E>(&self, now: Tick) -> Result<Option<Tick>, Error<E>> {
        self.policy
            .timeout
            .map(|span| now.after(span).ok_or(Error::TimeOverflow))
            .transpose()
    }

    pub(super) fn start<E>(&mut self, try_number: u32, now: Tick) -> Result<AttemptId, Error<E>> {
        debug_assert!(!self.waiters.is_empty() && self.due(now) == Some(try_number));
        let deadline = self.deadline(now)?;
        let attempt = AttemptId::new(self.next_attempt);
        self.next_attempt = self
            .next_attempt
            .checked_add(1)
            .ok_or(Error::AttemptExhausted)?;
        self.phase = Phase::Running {
            attempt,
            try_number,
            deadline,
        };
        Ok(attempt)
    }

    pub(super) fn detach(&mut self, reader: usize) {
        self.waiters.remove(&reader);
        // A pull can lose its last reader before the first driver handoff.
        if self.waiters.is_empty() && self.phase == Phase::Idle && !self.deferred {
            self.phase = Phase::Cancelled;
        }
    }

    pub(super) fn cancel_unread(&mut self) {
        debug_assert!(self.waiters.is_empty());
        if matches!(self.phase, Phase::Running { .. } | Phase::Backoff { .. }) {
            self.phase = Phase::Cancelled;
        }
        self.rerun = false;
    }

    pub(in crate::graph) fn withdraw(&mut self) {
        self.deferred = false;
        self.published = false;
        self.stale_since = None;
        if self.next_attempt != 0 {
            self.phase = Phase::Cancelled;
        }
    }

    fn invalidate<E>(&mut self, now: Tick, deferred: bool) -> Result<(), Error<E>> {
        self.deferred = deferred;
        if self.next_attempt == 0 {
            return Ok(());
        }
        let since = *self.stale_since.get_or_insert(now);
        if let Some(window) = self.policy.stale_while_revalidate {
            since.after(window).ok_or(Error::TimeOverflow)?;
        }
        if self.running().is_some() && self.policy.supersede == Supersede::AfterCurrent {
            self.rerun = !deferred;
        } else if deferred || self.phase != Phase::Ready {
            // Neither an old failure nor its backoff belongs to the new request.
            self.phase = Phase::Cancelled;
        }
        Ok(())
    }

    fn fail_try<E>(&mut self, try_number: u32, now: Tick) -> Result<(), Error<E>> {
        if self.deferred || std::mem::take(&mut self.rerun) {
            self.phase = Phase::Cancelled;
        } else if self.policy.retry.limit.permits_retry(try_number) {
            let retry_at = self
                .policy
                .retry
                .backoff
                .retry_at(try_number, now)
                .ok_or(Error::TimeOverflow)?;
            self.phase = Phase::Backoff {
                failed: try_number,
                retry_at,
            };
        } else {
            self.phase = Phase::Failed { tries: try_number };
        }
        Ok(())
    }

    fn elapse<E>(&mut self, now: Tick) -> Result<(), Error<E>> {
        if let Phase::Running { try_number, .. } = self.phase
            && self.expired(now)
        {
            self.fail_try(try_number, now)?;
        }
        Ok(())
    }

    pub(super) fn freshness(&self, now: Tick) -> Freshness {
        if !self.published {
            return Freshness::Nothing;
        }
        match (self.stale_since, self.policy.stale_while_revalidate) {
            (None, _) => Freshness::Fresh,
            (Some(since), Some(window)) => since
                .after(window)
                .filter(|end| now < *end)
                .map_or(Freshness::Nothing, Freshness::Stale),
            (Some(_), None) => Freshness::Nothing,
        }
    }

    /// The tick after `now` at which the record next wants
    /// [`Event::Elapse`] or its stale result stops being servable.
    pub(crate) fn wake(&self, now: Tick) -> Option<Tick> {
        let elapse = match self.phase {
            Phase::Running { deadline, .. } => deadline,
            Phase::Backoff { retry_at, .. } => (retry_at > now).then_some(retry_at),
            Phase::Idle | Phase::Ready | Phase::Failed { .. } | Phase::Cancelled => None,
        };
        let expiry = match self.freshness(now) {
            Freshness::Stale(end) => Some(end),
            Freshness::Fresh | Freshness::Nothing => None,
        };
        elapse.into_iter().chain(expiry).min()
    }
}
