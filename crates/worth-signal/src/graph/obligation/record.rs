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
    /// `waiter` no longer needs it.
    Release { waiter: usize },
    /// The request changed: any result so far is stale.
    Invalidate,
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
pub(crate) enum Freshness {
    /// Current.
    Fresh,
    /// Stale but within its revalidation window.
    Stale,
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
        }
    }

    /// The record after `event` at `now`, and what the host owes it.
    pub(crate) fn step(&self, event: Event, now: Tick) -> (Self, Vec<Effect>) {
        let mut next = self.clone();
        let mut effects = Vec::new();
        match event {
            Event::Await { waiter } => {
                next.waiters.insert(waiter);
                if next.needs_start() {
                    next.start(1, now, &mut effects);
                }
            }
            Event::Release { waiter } => {
                next.waiters.remove(&waiter);
                if next.waiters.is_empty() {
                    next.cancel(&mut effects);
                }
            }
            Event::Invalidate => next.invalidate(now, &mut effects),
            Event::Elapse => next.elapse(now, &mut effects),
        }
        (next, effects)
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

    fn running(&self) -> Option<AttemptId> {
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
    fn needs_start(&self) -> bool {
        match self.phase {
            Phase::Idle | Phase::Cancelled => true,
            Phase::Ready => self.stale_since.is_some(),
            Phase::Running { .. } | Phase::Backoff { .. } | Phase::Failed { .. } => false,
        }
    }

    fn start(&mut self, try_number: u32, now: Tick, effects: &mut Vec<Effect>) {
        let attempt = AttemptId::new(self.next_attempt);
        self.next_attempt += 1;
        let deadline = self.policy.timeout.map(|timeout| now.after(timeout));
        self.phase = Phase::Running {
            attempt,
            try_number,
            deadline,
        };
        effects.push(Effect::Start(attempt));
    }

    fn cancel(&mut self, effects: &mut Vec<Effect>) {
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

    /// An idle obligation has nothing computed or published to go stale.
    fn invalidate(&mut self, now: Tick, effects: &mut Vec<Effect>) {
        if self.phase == Phase::Idle {
            return;
        }
        self.stale_since.get_or_insert(now);
        match (self.phase, self.policy.supersede) {
            (Phase::Running { attempt, .. }, Supersede::Restart) => {
                effects.push(Effect::Abort(attempt));
                self.start(1, now, effects);
            }
            (Phase::Running { .. }, Supersede::AfterCurrent) => self.rerun = true,
            (Phase::Backoff { .. }, _) => self.start(1, now, effects),
            // The failure was the old request's.
            (Phase::Failed { .. }, _) if self.waiters.is_empty() => self.phase = Phase::Cancelled,
            (Phase::Failed { .. }, _) => self.start(1, now, effects),
            _ if !self.waiters.is_empty() && self.needs_start() => self.start(1, now, effects),
            _ => {}
        }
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
        if succeeded {
            self.published = true;
            if std::mem::take(&mut self.rerun) {
                self.start(1, now, effects);
            } else {
                self.stale_since = None;
                self.phase = Phase::Ready;
            }
        } else {
            self.fail_try(try_number, now, effects);
        }
        Ok(())
    }

    fn fail_try(&mut self, try_number: u32, now: Tick, effects: &mut Vec<Effect>) {
        if std::mem::take(&mut self.rerun) {
            return self.start(1, now, effects);
        }
        if try_number < self.policy.retry.max_attempts.get() {
            let retry_at = self.policy.retry.backoff.retry_at(try_number, now);
            self.phase = Phase::Backoff {
                failed: try_number,
                retry_at,
            };
        } else {
            self.phase = Phase::Failed { tries: try_number };
        }
    }

    fn elapse(&mut self, now: Tick, effects: &mut Vec<Effect>) {
        match self.phase {
            Phase::Running {
                attempt,
                try_number,
                deadline: Some(deadline),
            } if deadline <= now => {
                effects.push(Effect::Abort(attempt));
                self.fail_try(try_number, now, effects);
            }
            Phase::Backoff { failed, retry_at } if retry_at <= now => {
                self.start(failed + 1, now, effects)
            }
            Phase::Idle
            | Phase::Running { .. }
            | Phase::Backoff { .. }
            | Phase::Ready
            | Phase::Failed { .. }
            | Phase::Cancelled => {}
        }
    }

    pub(crate) fn freshness(&self, now: Tick) -> Freshness {
        if !self.published {
            return Freshness::Nothing;
        }
        match (self.stale_since, self.policy.stale_while_revalidate) {
            (None, _) => Freshness::Fresh,
            (Some(since), Some(window)) if now < since.after(window) => Freshness::Stale,
            _ => Freshness::Nothing,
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
        let expiry = match (
            self.freshness(now),
            self.stale_since,
            self.policy.stale_while_revalidate,
        ) {
            (Freshness::Stale, Some(since), Some(window)) => Some(since.after(window)),
            _ => None,
        };
        elapse.into_iter().chain(expiry).min()
    }

    /// Whether the record could have come from transitions: each phase's
    /// own shape, enough attempts issued for it, nobody waiting on a record owed a start, a current result only
    /// while ready, and a rerun only of a stale result.
    pub(crate) fn is_consistent(&self) -> bool {
        let max = self.policy.retry.max_attempts.get();
        let next = self.next_attempt;
        let issued = |count: u32| next >= u64::from(count);
        let phase_ok = match self.phase {
            Phase::Idle => !self.published && next == 0,
            Phase::Running {
                attempt,
                try_number,
                deadline,
            } => {
                // The running attempt is always the last one issued.
                attempt.get().checked_add(1) == Some(next)
                    && issued(try_number)
                    && (1..=max).contains(&try_number)
                    && deadline.is_some() == self.policy.timeout.is_some()
                    && !self.waiters.is_empty()
            }
            Phase::Backoff { failed, .. } => {
                (1..max).contains(&failed) && issued(failed) && !self.waiters.is_empty()
            }
            Phase::Ready => self.published && issued(1),
            Phase::Failed { tries } => (1..=max).contains(&tries) && issued(tries),
            Phase::Cancelled => issued(1),
        };
        let rerun_ok = !self.rerun
            || (self.running().is_some()
                && self.policy.supersede == Supersede::AfterCurrent
                && self.stale_since.is_some());
        let current_only_ready =
            !self.published || self.stale_since.is_some() || self.phase == Phase::Ready;
        phase_ok
            && rerun_ok
            && current_only_ready
            && !(self.needs_start() && !self.waiters.is_empty())
            && (self.stale_since.is_none() || next > 0)
    }
}
