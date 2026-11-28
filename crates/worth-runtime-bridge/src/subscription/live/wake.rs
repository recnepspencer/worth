use std::sync::{Condvar, Mutex, PoisonError};
use std::time::Duration;

/// A push notification that can be shared by several consumers. Checkpoint the
/// generation before reading, then wait for a change if there is no work.
#[derive(Debug, Default)]
pub struct BridgeLiveSubscriptionWake {
    generation: Mutex<u64>,
    changed: Condvar,
}

impl BridgeLiveSubscriptionWake {
    pub fn generation(&self) -> u64 {
        *self
            .generation
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Returns the new generation, or None when the caller's wait expires.
    pub fn wait_since(&self, generation: u64, timeout: Duration) -> Option<u64> {
        let (current, _) = self
            .changed
            .wait_timeout_while(
                self.generation
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner),
                timeout,
                |current| *current == generation,
            )
            .unwrap_or_else(PoisonError::into_inner);
        (*current != generation).then_some(*current)
    }

    pub(super) fn notify(&self) {
        let mut generation = self
            .generation
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        *generation = generation.wrapping_add(1);
        self.changed.notify_all();
    }
}
