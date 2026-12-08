//! One obligation's record and its pure transitions.

use std::collections::BTreeSet;

use crate::obligation::policy::{AsyncPolicy, AttemptId, Supersede, WaiterId};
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
    /// Every try failed.
    Failed { tries: u32 },
    /// Every waiter left before a result arrived.
    Cancelled,
}

/// Something that happened to an obligation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Event {
    /// `waiter` needs the result.
    Await { waiter: WaiterId },
    /// `waiter` no longer needs it.
    Release { waiter: WaiterId },
    /// The inputs changed: any result so far is stale.
    Invalidate,
    /// `attempt` finished.
    Settled {
        attempt: AttemptId,
        outcome: Outcome,
    },
    /// The clock moved: timeouts and backoffs may be due.
    Elapse,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Outcome {
    Succeeded,
    Failed,
}

/// What the host must do after a transition.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Command {
    /// Run `attempt`; report it with [`Event::Settled`].
    Start { attempt: AttemptId },
    /// Stop `attempt`; its settlement, if one comes, will be refused.
    Abort { attempt: AttemptId },
    /// Publish the result `attempt` produced.
    Publish { attempt: AttemptId },
    /// Report failure to every waiter.
    Fail { tries: u32 },
    /// Send [`Event::Elapse`] at `at`.
    Wake { at: Tick },
}

/// What a reader may be served now.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Serving {
    /// The published result, current.
    Fresh,
    /// The last published result, stale but within its revalidation window.
    Stale,
    /// Nothing may be served.
    Nothing,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Record {
    pub(crate) policy: AsyncPolicy,
    pub(crate) phase: Phase,
    /// The id the next start takes.
    pub(crate) next_attempt: u64,
    pub(crate) waiters: BTreeSet<WaiterId>,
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

    /// The record after `event` at `now`, and the commands it owes.
    pub(crate) fn step(&self, event: Event, now: Tick) -> Result<(Self, Vec<Command>), Error> {
        let mut next = self.clone();
        let mut commands = Vec::new();
        match event {
            Event::Await { waiter } => {
                next.waiters.insert(waiter);
                if next.needs_start() {
                    next.start(1, now, &mut commands);
                }
            }
            Event::Release { waiter } => {
                next.waiters.remove(&waiter);
                if next.waiters.is_empty() {
                    next.cancel(&mut commands);
                }
            }
            Event::Invalidate => next.invalidate(now, &mut commands),
            Event::Settled { attempt, outcome } => {
                next.settle(attempt, outcome, now, &mut commands)?
            }
            Event::Elapse => next.elapse(now, &mut commands),
        }
        Ok((next, commands))
    }

    fn running(&self) -> Option<AttemptId> {
        match self.phase {
            Phase::Running { attempt, .. } => Some(attempt),
            _ => None,
        }
    }

    /// Whether a waiter is owed a start: nothing is running or scheduled,
    /// and nothing current is published.
    fn needs_start(&self) -> bool {
        match self.phase {
            Phase::Idle | Phase::Cancelled => true,
            Phase::Ready | Phase::Failed { .. } => self.stale_since.is_some(),
            Phase::Running { .. } | Phase::Backoff { .. } => false,
        }
    }

    fn start(&mut self, try_number: u32, now: Tick, commands: &mut Vec<Command>) {
        let attempt = AttemptId::new(self.next_attempt);
        self.next_attempt += 1;
        let deadline = self.policy.timeout.map(|timeout| now.after(timeout));
        self.phase = Phase::Running {
            attempt,
            try_number,
            deadline,
        };
        commands.push(Command::Start { attempt });
        if let Some(at) = deadline {
            commands.push(Command::Wake { at });
        }
    }

    fn cancel(&mut self, commands: &mut Vec<Command>) {
        match self.phase {
            Phase::Running { attempt, .. } => {
                commands.push(Command::Abort { attempt });
                self.phase = Phase::Cancelled;
            }
            Phase::Backoff { .. } => self.phase = Phase::Cancelled,
            _ => {}
        }
        self.rerun = false;
    }

    /// An idle obligation has nothing computed or published to go stale.
    fn invalidate(&mut self, now: Tick, commands: &mut Vec<Command>) {
        if self.phase == Phase::Idle {
            return;
        }
        self.stale_since.get_or_insert(now);
        match (self.phase, self.policy.supersede) {
            (Phase::Running { attempt, .. }, Supersede::Restart) => {
                commands.push(Command::Abort { attempt });
                self.start(1, now, commands);
            }
            (Phase::Running { .. }, Supersede::AfterCurrent) => self.rerun = true,
            (Phase::Backoff { .. }, _) => self.start(1, now, commands),
            _ if !self.waiters.is_empty() && self.needs_start() => self.start(1, now, commands),
            _ => {}
        }
    }

    fn settle(
        &mut self,
        attempt: AttemptId,
        outcome: Outcome,
        now: Tick,
        commands: &mut Vec<Command>,
    ) -> Result<(), Error> {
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
        match outcome {
            Outcome::Succeeded => {
                commands.push(Command::Publish { attempt });
                self.published = true;
                if std::mem::take(&mut self.rerun) {
                    self.start(1, now, commands);
                } else {
                    self.stale_since = None;
                    self.phase = Phase::Ready;
                }
            }
            Outcome::Failed => self.fail_try(try_number, now, commands),
        }
        Ok(())
    }

    fn fail_try(&mut self, try_number: u32, now: Tick, commands: &mut Vec<Command>) {
        if std::mem::take(&mut self.rerun) {
            return self.start(1, now, commands);
        }
        if try_number < self.policy.retry.max_attempts.get() {
            let retry_at = self.policy.retry.backoff.retry_at(try_number, now);
            self.phase = Phase::Backoff {
                failed: try_number,
                retry_at,
            };
            commands.push(Command::Wake { at: retry_at });
        } else {
            self.phase = Phase::Failed { tries: try_number };
            commands.push(Command::Fail { tries: try_number });
        }
    }

    fn elapse(&mut self, now: Tick, commands: &mut Vec<Command>) {
        match self.phase {
            Phase::Running {
                attempt,
                try_number,
                deadline: Some(deadline),
            } if deadline <= now => {
                commands.push(Command::Abort { attempt });
                self.fail_try(try_number, now, commands);
            }
            Phase::Backoff { failed, retry_at } if retry_at <= now => {
                self.start(failed + 1, now, commands)
            }
            _ => {}
        }
    }

    pub(crate) fn serving(&self, now: Tick) -> Serving {
        if !self.published {
            return Serving::Nothing;
        }
        match (self.stale_since, self.policy.stale_while_revalidate) {
            (None, _) => Serving::Fresh,
            (Some(since), Some(window)) if now < since.after(window) => Serving::Stale,
            _ => Serving::Nothing,
        }
    }

    /// The tick at which the record next wants [`Event::Elapse`].
    pub(crate) fn wake(&self) -> Option<Tick> {
        match self.phase {
            Phase::Running { deadline, .. } => deadline,
            Phase::Backoff { retry_at, .. } => Some(retry_at),
            _ => None,
        }
    }

    /// Whether the record could have come from transitions.
    pub(crate) fn is_consistent(&self) -> bool {
        let max = self.policy.retry.max_attempts.get();
        let attempts_issued = |attempt: AttemptId| attempt.get() < self.next_attempt;
        let phase_ok = match self.phase {
            Phase::Idle => !self.published && self.next_attempt == 0,
            Phase::Running {
                attempt,
                try_number,
                deadline,
            } => {
                attempts_issued(attempt)
                    && (1..=max).contains(&try_number)
                    && deadline.is_some() == self.policy.timeout.is_some()
                    && !self.waiters.is_empty()
            }
            Phase::Backoff { failed, .. } => {
                (1..max).contains(&failed) && !self.waiters.is_empty() && !self.rerun
            }
            Phase::Ready => self.published && !self.rerun,
            Phase::Failed { tries } => (1..=max).contains(&tries) && !self.rerun,
            Phase::Cancelled => !self.rerun,
        };
        let rerun_ok = !self.rerun
            || (self.running().is_some() && self.policy.supersede == Supersede::AfterCurrent);
        phase_ok && rerun_ok && (self.stale_since.is_none() || self.next_attempt > 0)
    }
}
