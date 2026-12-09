//! The helper threads one request may run on at once, shared by every
//! operation nested inside it.

use std::sync::atomic::{AtomicUsize, Ordering};

/// The spare workers of one request: its policy's workers less the thread
/// that made the request. Operations take helpers without ever waiting, and
/// run inline on their own thread with whatever they got, so nesting can
/// neither multiply threads past the policy nor deadlock on a full lease.
#[derive(Debug)]
pub(crate) struct WorkerLease {
    spare: AtomicUsize,
}

impl WorkerLease {
    pub(crate) fn new(workers: usize) -> Self {
        Self {
            spare: AtomicUsize::new(workers.saturating_sub(1)),
        }
    }

    /// Takes up to `wanted` spare helpers, as many as are free now, held
    /// until the returned guard drops.
    pub(crate) fn take(&self, wanted: usize) -> Helpers<'_> {
        let mut spare = self.spare.load(Ordering::Acquire);
        loop {
            let held = spare.min(wanted);
            if held == 0 {
                return Helpers { lease: self, held };
            }
            match self.spare.compare_exchange_weak(
                spare,
                spare - held,
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(_) => return Helpers { lease: self, held },
                Err(now) => spare = now,
            }
        }
    }
}

/// Helpers taken from a [`WorkerLease`], returned to it on drop, unwinding
/// included.
pub(crate) struct Helpers<'l> {
    lease: &'l WorkerLease,
    held: usize,
}

impl Helpers<'_> {
    pub(crate) fn count(&self) -> usize {
        self.held
    }
}

impl Drop for Helpers<'_> {
    fn drop(&mut self) {
        if self.held > 0 {
            self.lease.spare.fetch_add(self.held, Ordering::AcqRel);
        }
    }
}
