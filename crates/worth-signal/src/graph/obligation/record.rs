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

/// Something that happened to an obligation. A waiter is the index of a
/// node whose last evaluation read the obligation's node.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Event {
    /// `waiter` needs the result.
    Await { waiter: usize },
    /// The request changed: any result so far is stale.
    Invalidate,
    /// A replacement is waiting for its temporal gate.
    Defer,
    /// The clock moved: timeouts and backoffs may be due.
    Elapse,
}

/// What the host must do about an attempt after a transition.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Effect {
    Start(AttemptId),
    Abort(AttemptId),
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

    /// The record after `event` at `now`, and what the host owes it.
    pub(crate) fn step<E>(
        &self,
        event: Event,
        now: Tick,
        unsent: Option<AttemptId>,
    ) -> Result<(Self, Vec<Effect>), Error<E>> {
        let mut next = self.clone();
        let mut effects = Vec::new();
        if let Some(attempt) = unsent {
            // Retire the queued identity. Abort retracts its unreported
            // command without sending the host a cancellation.
            effects.push(Effect::Abort(attempt));
            next.phase = Phase::Cancelled;
            next.rerun = false;
        }
        match event {
            Event::Await { waiter } => {
                next.waiters.insert(waiter);
                if next.needs_start() {
                    next.start(1, now, &mut effects)?;
                }
            }
            Event::Invalidate => next.invalidate(now, false, &mut effects)?,
            Event::Defer => next.invalidate(now, true, &mut effects)?,
            Event::Elapse => next.elapse(now, &mut effects)?,
        }
        Ok((next, effects))
    }

    /// The record after `attempt` finished at `now`, refusing an attempt
    /// that is not the one running.
    pub(crate) fn complete<E>(
        &self,
        attempt: AttemptId,
        succeeded: bool,
        now: Tick,
    ) -> Result<(Self, Vec<Effect>), Error<E>> {
        let mut next = self.clone();
        let mut effects = Vec::new();
        next.settle(attempt, succeeded, now, &mut effects)?;
        Ok((next, effects))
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

    fn start<E>(
        &mut self,
        try_number: u32,
        now: Tick,
        effects: &mut Vec<Effect>,
    ) -> Result<(), Error<E>> {
        let attempt = AttemptId::new(self.next_attempt);
        self.next_attempt = self
            .next_attempt
            .checked_add(1)
            .ok_or(Error::AttemptExhausted)?;
        let deadline = self
            .policy
            .timeout
            .map(|span| now.after(span).ok_or(Error::TimeOverflow))
            .transpose()?;
        self.phase = Phase::Running {
            attempt,
            try_number,
            deadline,
        };
        effects.push(Effect::Start(attempt));
        Ok(())
    }

    pub(super) fn cancel_unread(&mut self, effects: &mut Vec<Effect>) {
        if !self.waiters.is_empty() {
            return;
        }
        match self.phase {
            Phase::Running { attempt, .. } => {
                effects.push(Effect::Abort(attempt));
                self.phase = Phase::Cancelled;
            }
            Phase::Backoff { .. } => self.phase = Phase::Cancelled,
            Phase::Idle | Phase::Ready | Phase::Failed { .. } | Phase::Cancelled => {}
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

    /// An idle obligation has nothing computed or published to go stale.
    fn invalidate<E>(
        &mut self,
        now: Tick,
        deferred: bool,
        effects: &mut Vec<Effect>,
    ) -> Result<(), Error<E>> {
        self.deferred = deferred;
        if self.phase == Phase::Idle {
            if !deferred && !self.waiters.is_empty() {
                self.start(1, now, effects)?;
            }
            return Ok(());
        }
        let since = *self.stale_since.get_or_insert(now);
        if let Some(window) = self.policy.stale_while_revalidate {
            since.after(window).ok_or(Error::TimeOverflow)?;
        }
        if deferred {
            // Keep a serialized attempt, but even its completion cannot
            // dispatch a replacement until the pacing gate opens.
            self.rerun = false;
            if let Phase::Running { attempt, .. } = self.phase {
                if self.policy.supersede == Supersede::AfterCurrent {
                    return Ok(());
                }
                effects.push(Effect::Abort(attempt));
            }
            self.phase = Phase::Cancelled;
            return Ok(());
        }
        match (self.phase, self.policy.supersede) {
            (Phase::Running { attempt, .. }, Supersede::Restart) => {
                effects.push(Effect::Abort(attempt));
                self.start(1, now, effects)?;
            }
            (Phase::Running { .. }, Supersede::AfterCurrent) => self.rerun = true,
            (Phase::Backoff { .. }, _) => self.start(1, now, effects)?,
            // The failure was the old request's.
            (Phase::Failed { .. }, _) if self.waiters.is_empty() => self.phase = Phase::Cancelled,
            (Phase::Failed { .. }, _) => self.start(1, now, effects)?,
            _ if !self.waiters.is_empty() && self.needs_start() => self.start(1, now, effects)?,
            _ => {}
        }
        Ok(())
    }

    fn settle<E>(
        &mut self,
        attempt: AttemptId,
        succeeded: bool,
        now: Tick,
        effects: &mut Vec<Effect>,
    ) -> Result<(), Error<E>> {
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
        if self.expired(now) {
            return self.elapse(now, effects);
        }
        if succeeded {
            self.published = true;
            if self.deferred {
                self.phase = Phase::Ready;
            } else if std::mem::take(&mut self.rerun) {
                self.start(1, now, effects)?;
            } else {
                self.stale_since = None;
                self.phase = Phase::Ready;
            }
        } else {
            self.fail_try(try_number, now, effects)?;
        }
        Ok(())
    }

    fn fail_try<E>(
        &mut self,
        try_number: u32,
        now: Tick,
        effects: &mut Vec<Effect>,
    ) -> Result<(), Error<E>> {
        if self.deferred {
            self.phase = Phase::Cancelled;
            return Ok(());
        }
        if std::mem::take(&mut self.rerun) {
            return self.start(1, now, effects);
        }
        if self.policy.retry.limit.permits_retry(try_number) {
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

    fn elapse<E>(&mut self, now: Tick, effects: &mut Vec<Effect>) -> Result<(), Error<E>> {
        match self.phase {
            Phase::Running {
                attempt,
                try_number,
                ..
            } if self.expired(now) => {
                effects.push(Effect::Abort(attempt));
                self.fail_try(try_number, now, effects)?;
            }
            Phase::Backoff { failed, retry_at } if retry_at <= now => {
                self.start(failed.saturating_add(1), now, effects)?
            }
            Phase::Idle
            | Phase::Running { .. }
            | Phase::Backoff { .. }
            | Phase::Ready
            | Phase::Failed { .. }
            | Phase::Cancelled => {}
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
            Phase::Backoff { retry_at, .. } => Some(retry_at),
            Phase::Idle | Phase::Ready | Phase::Failed { .. } | Phase::Cancelled => None,
        };
        let expiry = match self.freshness(now) {
            Freshness::Stale(end) => Some(end),
            Freshness::Fresh | Freshness::Nothing => None,
        };
        elapse.into_iter().chain(expiry).min()
    }
}
