//! Reusable managed-mutation workers owned by one `PhysicalMutationRuntimeOwner`.
//!
//! A started mutation runs on a worker thread so its handle can be polled,
//! cancelled, or abandoned independently of the caller. A worker that finishes
//! parks instead of exiting, and the next started mutation is handed to a
//! parked worker. A new worker is created only when no parked worker is free,
//! so every accepted mutation starts at once and no mutation ever queues behind
//! another one: concurrency matches one fresh thread per mutation. At most
//! [`MAXIMUM_PARKED_WORKERS`] workers stay parked; the owner joins every worker
//! when it stops. Dispatch is modeled and proved in
//! `specs/lean/wal_append_handle` (`WorkerReuse`).
use std::collections::VecDeque;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};

pub(super) type MutationJob = Box<dyn FnOnce() + Send + 'static>;

/// Bound on idle workers retained between mutations.
pub(super) const MAXIMUM_PARKED_WORKERS: usize = 4;

/// Where one started mutation runs.
pub(super) enum MutationDispatch {
    /// A parked worker took the job: no thread was created.
    Parked,
    /// No worker is parked: the caller creates one that runs this job first.
    NeedsWorker(MutationJob),
}

#[derive(Default)]
pub(super) struct MutationWorkerPool {
    state: Mutex<PoolState>,
    ready: Condvar,
}

/// `parked == free + queued.len()`: each queued job is reserved for exactly
/// one parked worker, so a queued job never waits for a running mutation.
#[derive(Default)]
struct PoolState {
    queued: VecDeque<MutationJob>,
    free: usize,
    stopping: bool,
}

impl MutationWorkerPool {
    /// Hands `job` to a free parked worker, or returns it for a new worker.
    pub(super) fn dispatch(&self, job: MutationJob) -> MutationDispatch {
        let mut state = self.state();
        if state.stopping || state.free == 0 {
            return MutationDispatch::NeedsWorker(job);
        }
        state.free -= 1;
        state.queued.push_back(job);
        drop(state);
        self.ready.notify_one();
        MutationDispatch::Parked
    }

    /// Parked workers exit; running workers exit after their current job.
    pub(super) fn stop(&self) {
        self.state().stopping = true;
        self.ready.notify_all();
    }

    /// Body of one worker thread: run `first`, then every job handed to it
    /// while parked, until the pool stops, the parked bound is full, or a job
    /// panics (a panicked worker is never reused).
    pub(super) fn work(self: Arc<Self>, first: MutationJob) {
        let mut job = first;
        loop {
            if catch_unwind(AssertUnwindSafe(job)).is_err() {
                return;
            }
            let Some(next) = self.park() else {
                return;
            };
            job = next;
        }
    }

    fn park(&self) -> Option<MutationJob> {
        let mut state = self.state();
        if state.stopping || state.free + state.queued.len() >= MAXIMUM_PARKED_WORKERS {
            return None;
        }
        state.free += 1;
        loop {
            if let Some(job) = state.queued.pop_front() {
                return Some(job);
            }
            if state.stopping {
                state.free -= 1;
                return None;
            }
            state = self
                .ready
                .wait(state)
                .unwrap_or_else(std::sync::PoisonError::into_inner);
        }
    }

    fn state(&self) -> MutexGuard<'_, PoolState> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    #[cfg(test)]
    pub(super) fn parked(&self) -> usize {
        let state = self.state();
        state.free + state.queued.len()
    }
}

/// Joins workers that already exited (parked bound full or job panicked) so
/// their OS handles close; running and parked workers are kept.
pub(super) fn join_finished(workers: &mut Vec<std::thread::JoinHandle<()>>) {
    let mut index = 0;
    while index < workers.len() {
        if workers[index].is_finished() {
            let _ = workers.swap_remove(index).join();
        } else {
            index += 1;
        }
    }
}
