//! The helper threads one request may run on at once, shared by every
//! operation nested inside it.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

/// The spare workers of one request: its policy's workers less the thread
/// that made the request. Operations take helpers without ever waiting, and
/// run inline on their own thread with whatever they got, so nesting can
/// neither multiply threads past the policy nor deadlock on a full lease.
/// Clones share one count; a single-worker request has no helpers to share
/// and allocates nothing, keeping serial hot paths allocation-free.
#[derive(Clone, Debug)]
pub(crate) struct WorkerLease {
    spare: Option<Arc<AtomicUsize>>,
}

impl WorkerLease {
    pub(crate) fn new(workers: usize) -> Self {
        let spare = workers.saturating_sub(1);
        Self {
            spare: (spare > 0).then(|| Arc::new(AtomicUsize::new(spare))),
        }
    }

    /// Takes up to `wanted` spare helpers, as many as are free now, held
    /// until the returned guard drops.
    pub(crate) fn take(&self, wanted: usize) -> Helpers<'_> {
        let Some(lease) = self.spare.as_deref() else {
            return Helpers {
                lease: None,
                held: 0,
            };
        };
        let mut spare = lease.load(Ordering::Acquire);
        loop {
            let held = spare.min(wanted);
            if held == 0 {
                return Helpers { lease: None, held };
            }
            match lease.compare_exchange_weak(
                spare,
                spare - held,
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(_) => {
                    return Helpers {
                        lease: Some(lease),
                        held,
                    }
                }
                Err(now) => spare = now,
            }
        }
    }
}

/// Helpers taken from a [`WorkerLease`], returned to it on drop, unwinding
/// included.
pub(crate) struct Helpers<'l> {
    lease: Option<&'l AtomicUsize>,
    held: usize,
}

impl Helpers<'_> {
    pub(crate) fn count(&self) -> usize {
        self.held
    }
}

impl Drop for Helpers<'_> {
    fn drop(&mut self) {
        if let Some(lease) = self.lease {
            lease.fetch_add(self.held, Ordering::AcqRel);
        }
    }
}
