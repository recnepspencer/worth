//! Persistent scoped workers for borrowed kernels and request leases.

use std::num::NonZeroUsize;
use std::ops::Range;
use std::panic::{catch_unwind, resume_unwind, AssertUnwindSafe};
use std::sync::Barrier;
use std::thread::{self, ThreadId};

use scoped_thread_pool::Pool;

/// A fixed team shared by reference across indexed compute batches. Drop
/// waits for shutdown. Calls from this team's workers execute inline.
///
/// Inputs may borrow from the caller. Use independent, deterministic
/// callbacks: scheduling and the order of side effects are unspecified.
/// A panic is resumed on the caller after all dispatched jobs have joined.
pub struct ExecPool {
    workers: Workers,
    ids: Vec<ThreadId>,
}

impl ExecPool {
    /// Start exactly `workers` background threads.
    pub fn new(workers: NonZeroUsize) -> Self {
        let count = workers.get();
        let workers = Workers(Pool::new(count));
        // One rendezvous at construction records membership without global
        // state. A nested dispatch must never wait on its own saturated pool.
        let gate = Barrier::new(count);
        let ids = workers.collect(count, |_| {
            gate.wait();
            thread::current().id()
        });
        Self { workers, ids }
    }

    /// Map indices `0..len` and return results in ascending index order.
    pub fn par_map<R: Send>(&self, len: usize, map: impl Fn(usize) -> R + Sync) -> Vec<R> {
        self.chunks(len, |range| range.map(&map).collect::<Vec<_>>())
            .into_iter()
            .flatten()
            .collect()
    }

    /// Visit each index in `0..len` once on success, without collecting results.
    pub fn par_for_each(&self, len: usize, visit: impl Fn(usize) + Sync) {
        self.chunks(len, |range| range.for_each(&visit));
    }

    fn chunks<R: Send>(&self, len: usize, run: impl Fn(Range<usize>) -> R + Sync) -> Vec<R> {
        if len == 0 {
            return Vec::new();
        }
        if self.ids.contains(&thread::current().id()) {
            return vec![run(0..len)];
        }
        let n = len.min(self.ids.len());
        let boundary = |i: usize| i * (len / n) + i.min(len % n);
        self.workers
            .collect(n, |i| run(boundary(i)..boundary(i + 1)))
    }
}

/// The library blocks on a channel for work and a condition variable for
/// completion. It requires explicit shutdown even when its last owner drops.
pub(crate) struct Workers(pub(crate) Pool);

impl Workers {
    fn collect<R: Send>(&self, n: usize, run: impl Fn(usize) -> R + Sync) -> Vec<R> {
        let mut slots: Vec<_> = (0..n).map(|_| None).collect();
        let run = &run;
        self.0.scoped(|scope| {
            for (i, slot) in slots.iter_mut().enumerate() {
                scope.execute(move || {
                    *slot = Some(catch_unwind(AssertUnwindSafe(|| run(i))));
                });
            }
        });
        slots
            .into_iter()
            .flatten()
            .map(|result| result.unwrap_or_else(|payload| resume_unwind(payload)))
            .collect()
    }
}

impl Drop for Workers {
    fn drop(&mut self) {
        self.0.shutdown();
    }
}
