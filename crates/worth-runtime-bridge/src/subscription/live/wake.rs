use std::collections::BTreeMap;
use std::future::{poll_fn, Future};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::task::{Poll, Waker};
use std::time::Duration;

/// Checkpoint the generation before reading, then wait for a change when the
/// consumer has no work.
#[derive(Debug, Default)]
pub struct BridgeLiveSubscriptionWake {
    state: Mutex<WakeState>,
    changed: Condvar,
}

#[derive(Debug, Default)]
struct WakeState {
    generation: u64,
    next_waiter: u64,
    waiters: BTreeMap<u64, Waker>,
}

impl BridgeLiveSubscriptionWake {
    fn state(&self) -> MutexGuard<'_, WakeState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn generation(&self) -> u64 {
        self.state().generation
    }

    /// Returns the new generation, or None when the caller's wait expires.
    pub fn wait_since(&self, generation: u64, timeout: Duration) -> Option<u64> {
        let (current, _) = self
            .changed
            .wait_timeout_while(self.state(), timeout, |state| {
                state.generation == generation
            })
            .unwrap_or_else(PoisonError::into_inner);
        (current.generation != generation).then_some(current.generation)
    }

    /// Waits for a generation change without blocking the executor. Dropping
    /// this future unregisters its waiter.
    pub fn changed_since(&self, generation: u64) -> impl Future<Output = u64> + '_ {
        let mut waiter = WakeWaiter {
            wake: self,
            id: None,
        };
        poll_fn(move |cx| waiter.poll(generation, cx.waker()))
    }

    pub(super) fn notify(&self) {
        let waiters = {
            let mut state = self.state();
            state.generation = state.generation.wrapping_add(1);
            self.changed.notify_all();
            std::mem::take(&mut state.waiters)
        };
        for (_, waiter) in waiters {
            waiter.wake();
        }
    }
}

/// Notifications for deliveries already enqueued by the publication owner.
#[derive(Default)]
#[must_use]
pub struct BridgeLivePublicationWakes(Vec<Arc<BridgeLiveSubscriptionWake>>);

impl BridgeLivePublicationWakes {
    pub(super) fn collect(
        wakes: impl IntoIterator<Item = Arc<BridgeLiveSubscriptionWake>>,
    ) -> Self {
        Self(wakes.into_iter().collect())
    }

    pub fn extend(&mut self, other: Self) {
        self.0.extend(other.0);
    }

    /// Wakers can reenter the application. Release publication guards first.
    pub fn wake(self) {
        for wake in self.0 {
            wake.notify();
        }
    }
}

struct WakeWaiter<'a> {
    wake: &'a BridgeLiveSubscriptionWake,
    id: Option<u64>,
}

impl WakeWaiter<'_> {
    fn poll(&mut self, generation: u64, waker: &Waker) -> Poll<u64> {
        let mut state = self.wake.state();
        if state.generation != generation {
            return Poll::Ready(state.generation);
        }
        let id = *self.id.get_or_insert_with(|| {
            let id = state.next_waiter;
            state.next_waiter = id
                .checked_add(1)
                .expect("live wake waiter identities exhausted");
            id
        });
        state.waiters.insert(id, waker.clone());
        Poll::Pending
    }
}

impl Drop for WakeWaiter<'_> {
    fn drop(&mut self) {
        if let Some(id) = self.id {
            self.wake.state().waiters.remove(&id);
        }
    }
}
