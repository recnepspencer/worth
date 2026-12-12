//! Exclusive ownership of WAL I/O while the state lock is released.

use std::sync::MutexGuard;

use super::{Error, WalLog, WalState};

pub(super) struct Leadership<'a> {
    log: &'a WalLog,
    finished: bool,
}

impl<'a> Leadership<'a> {
    pub(super) fn take(log: &'a WalLog, mut state: MutexGuard<'a, WalState>) -> Self {
        state.leader = true;
        Self {
            log,
            finished: false,
        }
    }

    /// Waiters can only inspect the round after the caller has applied
    /// its result and released the returned state lock.
    pub(super) fn finish(mut self) -> MutexGuard<'a, WalState> {
        let mut state = self.log.lock();
        state.leader = false;
        self.finished = true;
        self.log.turn.notify_all();
        state
    }
}

impl Drop for Leadership<'_> {
    fn drop(&mut self) {
        if !self.finished {
            // A panicking device may have written any prefix of the
            // detached tail. Only reopen can establish the next position.
            let mut state = self.log.lock();
            self.log.health.fuse(&Error::Poisoned);
            state.leader = false;
            self.log.turn.notify_all();
        }
    }
}
