//! Reusable managed-mutation workers owned by one `PhysicalMutationRuntimeOwner`.
//!
//! A started mutation runs on a worker thread so its handle can be polled,
//! cancelled, or abandoned independently of the caller. A worker that finishes
//! parks instead of exiting, and the next started mutation is handed to a
//! parked worker. A new worker is created only when no parked worker is free,
//! so every accepted mutation starts at once and no mutation ever queues behind
//! another one: concurrency matches one fresh thread per mutation. The
//! host parallelism bounds the number of parked workers; the owner joins every worker
//! when it stops. Dispatch is modeled and proved in
//! `specs/lean/wal_append_handle` (`WorkerReuse`).
use std::collections::VecDeque;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::JoinHandle;

pub(super) type MutationJob = Box<dyn FnOnce() + Send + 'static>;

/// Where one started mutation runs.
pub(super) enum MutationDispatch {
    /// A parked worker took the job: no thread was created.
    Parked,
    /// No worker is parked: the caller creates one that runs this job first.
    NeedsWorker(MutationJob),
}

pub(super) struct MutationWorkerPool {
    maximum_parked: usize,
    exited: AtomicUsize,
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

impl Default for MutationWorkerPool {
    fn default() -> Self {
        Self::new(std::thread::available_parallelism().map_or(1, usize::from))
    }
}

impl MutationWorkerPool {
    pub(super) fn new(maximum_parked: usize) -> Self {
        Self {
            maximum_parked,
            exited: AtomicUsize::new(0),
            state: Mutex::default(),
            ready: Condvar::new(),
        }
    }

    /// The exit signal is published after the last job drops its owner.
    /// Joining signaled workers under the dispatch lock cannot wait on an
    /// active job, and also covers the interval before is_finished turns true.
    fn reap_exited(&self, workers: &mut Vec<MutationWorker>) {
        if self.exited.swap(0, Ordering::AcqRel) == 0 {
            return;
        }
        let mut index = 0;
        while index < workers.len() {
            if workers[index].exited.load(Ordering::Acquire) {
                workers.swap_remove(index).join();
            } else {
                index += 1;
            }
        }
    }

    /// Hands `job` to a free parked worker, or returns it for a new worker.
    pub(super) fn dispatch(
        &self,
        workers: &mut Vec<MutationWorker>,
        job: MutationJob,
    ) -> MutationDispatch {
        self.reap_exited(workers);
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
    pub(super) fn work(self: Arc<Self>, first: MutationJob, exited: Arc<AtomicBool>) {
        struct Exit<'a>(&'a AtomicBool, &'a AtomicUsize);

        impl Drop for Exit<'_> {
            fn drop(&mut self) {
                self.0.store(true, Ordering::Release);
                self.1.fetch_add(1, Ordering::Release);
            }
        }

        let _exit = Exit(&exited, &self.exited);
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
        if state.stopping || state.free + state.queued.len() >= self.maximum_parked {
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

pub(super) struct MutationWorker {
    handle: JoinHandle<()>,
    exited: Arc<AtomicBool>,
}

impl MutationWorker {
    pub(super) fn new(handle: JoinHandle<()>, exited: Arc<AtomicBool>) -> Self {
        Self { handle, exited }
    }

    #[cfg(test)]
    pub(super) fn has_exited(&self) -> bool {
        self.handle.is_finished()
    }

    pub(super) fn join(self) {
        let _ = self.handle.join();
    }
}
