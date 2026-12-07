//! The bounded fair blocking permit gate for physical I/O.
//!
//! Foreground and background callers share `total` permits; background holds
//! at most `background` of them. A caller that cannot be granted waits on its
//! lane's condition variable until a permit frees, its deadline passes or it
//! is cancelled. It is never refused for fairness. After three consecutive
//! foreground grants while a background caller waits, the next free permit
//! goes to background. Committed settlement bypasses the queue entirely.
//! Shutdown-bound work blocks on its condition variable until a release or
//! shutdown notifies it; work with a token or deadline observes them while
//! it waits.
use std::num::NonZeroUsize;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use super::{AdmissibleWork, CommittedSettlement, ExecutorRefusal};

/// Foreground grants a waiting background caller tolerates before its turn.
const FOREGROUND_TURNS: u8 = 3;
/// Cancellation tokens cannot wake a condition variable, so waits observe
/// them at this cadence.
const CANCELLATION_SLICE: Duration = Duration::from_millis(2);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IoPermitGateLimits {
    total: usize,
    background: usize,
}

impl IoPermitGateLimits {
    /// `foreground` permits shared by both lanes, of which background may
    /// hold at most `background`.
    pub fn new(foreground: NonZeroUsize, background: NonZeroUsize) -> Self {
        Self {
            total: foreground.get(),
            background: background.get().min(foreground.get()),
        }
    }
}

/// Counters the gate keeps of its grants and queues.
#[cfg(test)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct IoPermitGateObservation {
    pub foreground_grants: u64,
    pub background_grants: u64,
    pub settlement_grants: u64,
    pub active: usize,
    pub waiting_foreground: usize,
    pub waiting_background: usize,
}

#[derive(Clone)]
pub struct IoPermitGate {
    shared: Arc<GateShared>,
}

struct GateShared {
    limits: IoPermitGateLimits,
    inner: Mutex<GateState>,
    fg_cv: Condvar,
    bg_cv: Condvar,
    /// Signalled whenever the last permit, settlement or scope is released.
    idle_cv: Condvar,
}

#[derive(Default)]
struct GateState {
    active_fg: usize,
    active_bg: usize,
    active_settlements: usize,
    waiting_fg: usize,
    waiting_bg: usize,
    fg_since_bg: u8,
    active_maintenance: usize,
    shutting_down: bool,
    #[cfg(test)]
    observed: IoPermitGateObservation,
}

/// A held refusable permit; dropping it releases the permit.
#[must_use = "dropping an IoPermit releases it at once"]
pub struct IoPermit {
    shared: Arc<GateShared>,
    foreground: bool,
}

/// A held settlement permit. It never waited and is never refused.
#[must_use = "dropping a SettlementPermit releases it at once"]
pub struct SettlementPermit {
    shared: Arc<GateShared>,
}

mod sealed {
    pub trait Held {}
}

/// Proof that the caller holds a gate permit. Artifact locks demand it, so
/// the `IoPermitGate` -> `ArtifactSyncLock` order is checked by the compiler.
pub trait HeldIoPermit: sealed::Held {}

impl sealed::Held for IoPermit {}
impl HeldIoPermit for IoPermit {}
impl sealed::Held for SettlementPermit {}
impl HeldIoPermit for SettlementPermit {}

impl GateState {
    fn background_owed(&self, limits: IoPermitGateLimits) -> bool {
        self.waiting_bg > 0
            && self.fg_since_bg >= FOREGROUND_TURNS
            && self.active_bg < limits.background
    }

    fn has_free_permit(&self, limits: IoPermitGateLimits) -> bool {
        self.active_fg + self.active_bg < limits.total
    }

    fn admits(&self, foreground: bool, limits: IoPermitGateLimits) -> bool {
        if !self.has_free_permit(limits) {
            return false;
        }
        if foreground {
            return !self.background_owed(limits);
        }
        self.active_bg < limits.background
            && (self.waiting_fg == 0 || self.fg_since_bg >= FOREGROUND_TURNS)
    }

    fn leave_queue(&mut self, foreground: bool) {
        if foreground {
            self.waiting_fg -= 1;
        } else {
            self.waiting_bg -= 1;
        }
    }

    fn grant(&mut self, foreground: bool) {
        if foreground {
            if self.waiting_bg > 0 {
                self.fg_since_bg = self.fg_since_bg.saturating_add(1);
            }
            self.active_fg += 1;
            #[cfg(test)]
            {
                self.observed.foreground_grants += 1;
            }
        } else {
            self.fg_since_bg = 0;
            self.active_bg += 1;
            #[cfg(test)]
            {
                self.observed.background_grants += 1;
            }
        }
    }
}

impl GateState {
    const fn is_idle(&self) -> bool {
        self.active_fg + self.active_bg + self.active_settlements + self.active_maintenance == 0
    }
}

impl IoPermitGate {
    pub fn new(limits: IoPermitGateLimits) -> Self {
        Self {
            shared: Arc::new(GateShared {
                limits,
                inner: Mutex::new(GateState::default()),
                fg_cv: Condvar::new(),
                bg_cv: Condvar::new(),
                idle_cv: Condvar::new(),
            }),
        }
    }

    /// Waits fairly for a permit in `work`'s lane. Refuses only before
    /// effects: cancellation, an expired deadline or shutdown.
    pub fn acquire(&self, work: &AdmissibleWork<'_>) -> Result<IoPermit, ExecutorRefusal> {
        work.check_before_effects()?;
        let foreground = work.lane().is_foreground();
        let limits = self.shared.limits;
        let mut state = self.shared.lock();
        if foreground {
            state.waiting_fg += 1;
        } else {
            state.waiting_bg += 1;
        }
        loop {
            let refusal = if state.shutting_down {
                Err(ExecutorRefusal::ShuttingDown)
            } else {
                work.check_before_effects()
            };
            if let Err(refusal) = refusal {
                state.leave_queue(foreground);
                self.shared.wake(&state);
                return Err(refusal);
            }
            if state.admits(foreground, limits) {
                break;
            }
            let cv = if foreground {
                &self.shared.fg_cv
            } else {
                &self.shared.bg_cv
            };
            if work.is_shutdown_bound() {
                state = cv.wait(state).unwrap_or_else(PoisonError::into_inner);
                continue;
            }
            let slice = work.deadline().map_or(CANCELLATION_SLICE, |deadline| {
                deadline.remaining().min(CANCELLATION_SLICE)
            });
            state = cv
                .wait_timeout(state, slice)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
        state.leave_queue(foreground);
        state.grant(foreground);
        self.shared.wake(&state);
        drop(state);
        Ok(IoPermit {
            shared: Arc::clone(&self.shared),
            foreground,
        })
    }

    /// Grants committed settlement a permit without queueing. Fairness,
    /// capacity and shutdown never refuse or delay it.
    pub fn acquire_settlement_priority(
        &self,
        _settlement: &CommittedSettlement,
    ) -> SettlementPermit {
        let mut state = self.shared.lock();
        state.active_settlements += 1;
        #[cfg(test)]
        {
            state.observed.settlement_grants += 1;
        }
        drop(state);
        SettlementPermit {
            shared: Arc::clone(&self.shared),
        }
    }

    /// Refuses every later and waiting admission. Held permits and
    /// settlements continue.
    pub fn begin_shutdown(&self) {
        let mut state = self.shared.lock();
        state.shutting_down = true;
        self.shared.fg_cv.notify_all();
        self.shared.bg_cv.notify_all();
        drop(state);
    }

    pub fn is_shutting_down(&self) -> bool {
        self.shared.lock().shutting_down
    }

    /// How many permits, settlements and maintenance scopes are held now.
    pub fn held(&self) -> usize {
        let state = self.shared.lock();
        state.active_fg + state.active_bg + state.active_settlements + state.active_maintenance
    }

    /// Waits until no permit, settlement or maintenance scope is held. The
    /// release that empties the gate wakes it; it never polls.
    pub fn await_quiescent(&self) {
        let mut state = self.shared.lock();
        while !state.is_idle() {
            state = self
                .shared
                .idle_cv
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }

    /// Opens a maintenance fence, refusing once shutdown began.
    pub(super) fn enter_maintenance(&self) -> Result<(), ExecutorRefusal> {
        let mut state = self.shared.lock();
        if state.shutting_down {
            return Err(ExecutorRefusal::ShuttingDown);
        }
        state.active_maintenance += 1;
        Ok(())
    }

    pub(super) fn leave_maintenance(&self) {
        let mut state = self.shared.lock();
        state.active_maintenance -= 1;
        self.shared.wake_idle(&state);
    }

    #[cfg(test)]
    pub(super) fn active_maintenance(&self) -> usize {
        self.shared.lock().active_maintenance
    }

    #[cfg(test)]
    pub(crate) fn observe(&self) -> IoPermitGateObservation {
        let state = self.shared.lock();
        IoPermitGateObservation {
            active: state.active_fg + state.active_bg + state.active_settlements,
            waiting_foreground: state.waiting_fg,
            waiting_background: state.waiting_bg,
            ..state.observed
        }
    }
}

impl GateShared {
    fn lock(&self) -> MutexGuard<'_, GateState> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Wakes a quiescence wait once the last holder left.
    fn wake_idle(&self, state: &GateState) {
        if state.is_idle() {
            self.idle_cv.notify_all();
        }
    }

    /// Wakes every waiter whose predicate the last state change may have
    /// satisfied. Waiters recheck their predicate under the mutex.
    fn wake(&self, state: &GateState) {
        if state.waiting_fg > 0 {
            self.fg_cv.notify_all();
        }
        if state.waiting_bg > 0 {
            self.bg_cv.notify_all();
        }
    }
}

impl Drop for IoPermit {
    fn drop(&mut self) {
        let mut state = self.shared.lock();
        if self.foreground {
            state.active_fg -= 1;
        } else {
            state.active_bg -= 1;
        }
        self.shared.wake(&state);
        self.shared.wake_idle(&state);
    }
}

impl Drop for SettlementPermit {
    fn drop(&mut self) {
        let mut state = self.shared.lock();
        state.active_settlements -= 1;
        self.shared.wake(&state);
        self.shared.wake_idle(&state);
    }
}

#[cfg(test)]
mod tests;
