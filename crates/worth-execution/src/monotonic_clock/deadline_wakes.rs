//! One-shot notifications driven by the controlled clock's own advances.
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, Weak};
use std::task::Waker;
use std::time::Instant;

use super::MonotonicClock;

const MAXIMUM_PENDING_DEADLINES: usize = 4096;
type DeadlineKey = (Instant, u64);

#[derive(Default)]
pub(super) struct ControlledDeadlineWakes(Mutex<Deadlines>);

#[derive(Default)]
struct Deadlines {
    next_id: u64,
    pending: BTreeMap<DeadlineKey, Waker>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ControlledDeadlineRegistrationDenial {
    CapacityExceeded,
    OrdinalExhausted,
    TimelineUnavailable,
}

/// Dropping this registration removes its still-pending wake.
pub struct ControlledDeadlineRegistration {
    owner: Weak<ControlledDeadlineWakes>,
    key: DeadlineKey,
}

impl MonotonicClock {
    /// Arrange a one-shot wake at the deadline of a controlled clock. A clock
    /// sampled by an external timer returns `None`. An already-due deadline
    /// also returns `None` and wakes the caller before returning.
    pub fn register_controlled_deadline(
        &self,
        due: Instant,
        waker: &Waker,
    ) -> Result<Option<ControlledDeadlineRegistration>, ControlledDeadlineRegistrationDenial> {
        use ControlledDeadlineRegistrationDenial as Denial;
        let Some(owner) = &self.controlled_deadlines else {
            return Ok(None);
        };
        let mut state = owner
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let now = self.now_on_timeline().ok_or(Denial::TimelineUnavailable)?;
        if due <= now {
            drop(state);
            waker.wake_by_ref();
            return Ok(None);
        }
        if state.pending.len() >= MAXIMUM_PENDING_DEADLINES {
            return Err(Denial::CapacityExceeded);
        }
        let key = (due, state.next_id);
        state.next_id = state
            .next_id
            .checked_add(1)
            .ok_or(Denial::OrdinalExhausted)?;
        state.pending.insert(key, waker.clone());
        Ok(Some(ControlledDeadlineRegistration {
            owner: Arc::downgrade(owner),
            key,
        }))
    }
}

impl ControlledDeadlineWakes {
    pub(super) fn wake_due(&self, now: Instant) {
        let ready = {
            let mut state = self
                .0
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let mut ready = Vec::new();
            while state
                .pending
                .first_key_value()
                .is_some_and(|((due, _), _)| *due <= now)
            {
                let (_, waker) = state
                    .pending
                    .pop_first()
                    .expect("an eligible deadline is queued");
                ready.push(waker);
            }
            ready
        };
        for waker in ready {
            waker.wake();
        }
    }
}

impl Drop for ControlledDeadlineRegistration {
    fn drop(&mut self) {
        if let Some(owner) = self.owner.upgrade() {
            let waker = owner
                .0
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .pending
                .remove(&self.key);
            drop(waker);
        }
    }
}
