use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};
use std::time::{Duration, Instant};

#[cfg(test)]
mod cancellation_tests;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryRequestInterruption {
    Cancelled,
    DeadlineExceeded,
}

/// The flag every lease of this request observes, so a cancelled request
/// stops at the next checkpoint of any pattern it runs. Only
/// [`WorthQueryCancellationSource::cancel`] sets it, and that wakes every
/// waiter: leases and serial runs see an observe-only token.
#[derive(Default)]
struct CancellationState {
    cancelled: worth_execution::CancellationSource,
    waiters: Mutex<Vec<(std::sync::Weak<()>, Waker)>>,
}

#[derive(Clone, Default)]
pub struct WorthQueryCancellationSource {
    state: Arc<CancellationState>,
}

impl WorthQueryCancellationSource {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn token(&self) -> WorthQueryCancellationToken {
        WorthQueryCancellationToken {
            state: Arc::clone(&self.state),
        }
    }

    pub fn cancel(&self) {
        if self.state.cancelled.is_cancelled() {
            return;
        }
        self.state.cancelled.cancel();
        let waiters = {
            let mut waiters = self
                .state
                .waiters
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            std::mem::take(&mut *waiters)
        };
        for (_, waiter) in waiters {
            waiter.wake();
        }
    }
}

#[derive(Clone)]
pub struct WorthQueryCancellationToken {
    state: Arc<CancellationState>,
}

impl WorthQueryCancellationToken {
    pub fn is_cancelled(&self) -> bool {
        self.state.cancelled.is_cancelled()
    }

    /// The signal an execution lease or serial request of this request
    /// carries: an observe-only view, set when the source cancels.
    pub fn execution_token(&self) -> worth_execution::CancellationToken {
        self.state.cancelled.token()
    }

    pub fn cancelled(&self) -> WorthQueryCancellationFuture<'_> {
        WorthQueryCancellationFuture {
            token: self,
            registration: Arc::new(()),
        }
    }
}

pub struct WorthQueryCancellationFuture<'a> {
    token: &'a WorthQueryCancellationToken,
    registration: Arc<()>,
}

impl Future for WorthQueryCancellationFuture<'_> {
    type Output = ();

    fn poll(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Self::Output> {
        if self.token.is_cancelled() {
            return Poll::Ready(());
        }
        let mut waiters = self
            .token
            .state
            .waiters
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if self.token.is_cancelled() {
            return Poll::Ready(());
        }
        let identity = Arc::downgrade(&self.registration);
        if let Some((_, waiter)) = waiters.iter_mut().find(|(key, _)| key.ptr_eq(&identity)) {
            waiter.clone_from(context.waker());
        } else {
            waiters.push((identity, context.waker().clone()));
        }
        Poll::Pending
    }
}

impl Drop for WorthQueryCancellationFuture<'_> {
    fn drop(&mut self) {
        let identity = Arc::downgrade(&self.registration);
        self.token
            .state
            .waiters
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .retain(|(key, _)| !key.ptr_eq(&identity));
    }
}

#[derive(Clone)]
pub struct WorthQueryRequestScope {
    deadline: Option<worth_execution::MonotonicDeadline>,
    clock: super::WorthQueryAdmissionClock,
    cancellation: WorthQueryCancellationToken,
}

/// An absent deadline is unbounded, never an elapsed deadline.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryRequestTimeRemaining {
    Unbounded,
    Remaining(Duration),
    Elapsed,
}

impl WorthQueryRequestScope {
    /// A request may be cancellation-only; `None` supplies no wall-clock deadline.
    pub fn new(
        deadline: Option<Instant>,
        cancellation: WorthQueryCancellationToken,
        clock: super::WorthQueryAdmissionClock,
    ) -> Self {
        Self {
            deadline: deadline.map(|instant| clock.deadline_at(instant)),
            cancellation,
            clock,
        }
    }

    pub fn clock(&self) -> &super::WorthQueryAdmissionClock {
        &self.clock
    }

    pub fn deadline(&self) -> Option<worth_execution::MonotonicDeadline> {
        self.deadline.clone()
    }

    /// Limit this request further on its own clock, preserving existing limits.
    pub fn bounded_by(mut self, until: Instant) -> Self {
        let bound = self.clock.deadline_at(until);
        self.deadline = Some(match self.deadline.take() {
            Some(existing) => existing.meet(bound),
            None => bound,
        });
        self
    }

    pub fn cancellation(&self) -> &WorthQueryCancellationToken {
        &self.cancellation
    }

    pub fn remaining(&self) -> WorthQueryRequestTimeRemaining {
        match self.deadline.as_ref() {
            None => WorthQueryRequestTimeRemaining::Unbounded,
            Some(deadline) => match deadline.remaining() {
                Duration::ZERO => WorthQueryRequestTimeRemaining::Elapsed,
                remaining => WorthQueryRequestTimeRemaining::Remaining(remaining),
            },
        }
    }

    pub fn interruption(&self) -> Option<WorthQueryRequestInterruption> {
        if self.cancellation.is_cancelled() {
            Some(WorthQueryRequestInterruption::Cancelled)
        } else if self
            .deadline
            .as_ref()
            .is_some_and(worth_execution::MonotonicDeadline::is_elapsed)
        {
            Some(WorthQueryRequestInterruption::DeadlineExceeded)
        } else {
            None
        }
    }

    /// Returns whether both values describe the same admitted request.
    /// Clones remain equivalent because they retain the same cancellation
    /// source and exact deadline.
    pub fn same_request(&self, other: &Self) -> bool {
        self.clock.same_clock(&other.clock)
            && self.deadline == other.deadline
            && Arc::ptr_eq(&self.cancellation.state, &other.cancellation.state)
    }
}

impl std::fmt::Debug for WorthQueryRequestScope {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("WorthQueryRequestScope")
            .field("deadline", &self.deadline)
            .field("cancelled", &self.cancellation.is_cancelled())
            .finish()
    }
}

crate::query_denial_report!(WorthQueryRequestInterruption, denial => {
    use crate::query_denial_description as description;
    match denial {
        Self::Cancelled => description!(
            "query.admission.request_interruption.cancelled",
            Cancelled,
            "Request interruption: cancelled.",
        ),
        Self::DeadlineExceeded => description!(
            "query.admission.request_interruption.deadline_exceeded",
            DeadlineElapsed,
            "Request interruption: deadline exceeded.",
        ),
    }
});

impl std::error::Error for WorthQueryRequestInterruption {}
