//! The helper threads one request may run on at once, shared by every
//! operation nested inside it.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use crate::helping::{Handoff, HelperThreads};
use crate::kernel;
use crate::pool::Workers;

/// The spare workers of one request: its policy's workers less the thread
/// that made the request. Operations take helpers without ever waiting, and
/// run inline on their own thread with whatever they got, so nesting can
/// neither multiply threads past the policy nor deadlock on a full lease.
/// Clones share one count; a single-worker request has no helpers to share
/// and allocates nothing, keeping serial hot paths allocation-free.
#[derive(Clone, Debug)]
pub(crate) struct WorkerLease {
    team: Option<Arc<Team>>,
    reported: Option<HelperThreads>,
}

struct Team {
    spare: AtomicUsize,
    capacity: usize,
    workers: OnceLock<Workers>,
    growth: Mutex<usize>,
}

impl std::fmt::Debug for Team {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Team")
            .field("spare", &self.spare)
            .finish_non_exhaustive()
    }
}

impl Team {
    fn workers(&self, needed: usize) -> &Workers {
        let workers = self
            .workers
            .get_or_init(|| Workers(scoped_thread_pool::Pool::empty()));
        let mut size = self
            .growth
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        while *size < needed {
            workers.0.expand();
            *size += 1;
        }
        workers
    }
}

impl WorkerLease {
    pub(crate) fn new(workers: usize) -> Self {
        let spare = workers.saturating_sub(1);
        Self {
            team: (spare > 0).then(|| {
                Arc::new(Team {
                    spare: AtomicUsize::new(spare),
                    capacity: spare,
                    workers: OnceLock::new(),
                    growth: Mutex::new(0),
                })
            }),
            reported: None,
        }
    }

    pub(crate) fn report_to(&mut self, threads: &HelperThreads) {
        self.reported = Some(threads.clone());
    }

    /// Takes up to `wanted` spare helpers, as many as are free now, held
    /// until the returned guard drops.
    pub(crate) fn take(&self, wanted: usize) -> Option<Helpers<'_>> {
        let team = self.team.as_deref()?;
        let lease = &team.spare;
        let mut spare = lease.load(Ordering::Acquire);
        loop {
            let (remaining, held) = kernel::reserve(spare, wanted);
            if held == 0 {
                return None;
            }
            match lease.compare_exchange_weak(spare, remaining, Ordering::AcqRel, Ordering::Acquire)
            {
                Ok(_) => {
                    return Some(Helpers {
                        team,
                        handoff: Handoff::new(self.reported.clone()),
                        held,
                        needed: team.capacity - remaining,
                    })
                }
                Err(now) => spare = now,
            }
        }
    }
}

/// Helpers taken from a [`WorkerLease`], returned to it on drop, unwinding
/// included.
pub(crate) struct Helpers<'l> {
    team: &'l Team,
    pub(crate) handoff: Handoff,
    held: usize,
    needed: usize,
}

impl Helpers<'_> {
    /// Grow to cover every outstanding permit, including parents waiting
    /// for nested forks. Never hold the growth lock across a callback.
    pub(crate) fn scope<'a, R>(&self, run: impl FnOnce(&scoped_thread_pool::Scope<'a>) -> R) -> R {
        self.team.workers(self.needed).0.scoped(run)
    }

    pub(crate) fn count(&self) -> usize {
        self.held
    }
}

impl Drop for Helpers<'_> {
    fn drop(&mut self) {
        self.team.spare.fetch_add(self.held, Ordering::AcqRel);
    }
}
