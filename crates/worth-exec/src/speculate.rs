//! Speculative parallel runs of ordered pieces: claimed in order by the
//! calling thread and the helpers it leased, stopped early once a serial run
//! would have stopped.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use std::thread;

use crate::allowance::Allowance;
use crate::budget::ExecutionRequestPolicy;
use crate::ledger::WorkLedger;
use crate::work::{Attempt, Spawner, Work};

/// Runs items on the calling thread and `helpers` more, claiming them in
/// item order, until one fails, the settled prefix passes `allowance`, or the
/// request is cancelled.
pub(crate) fn speculate<T, R, E, F>(
    items: &[T],
    map: &F,
    helpers: usize,
    allowance: Allowance,
    spawner: &Spawner,
    policy: ExecutionRequestPolicy,
) -> Vec<Option<Attempt<R, E>>>
where
    T: Sync,
    R: Send,
    E: Send,
    F: Fn(&Work, &T) -> Result<R, E> + Sync,
{
    let claim = AtomicUsize::new(0);
    let stop = AtomicUsize::new(usize::MAX);
    let prefix = Mutex::new(Prefix::new(items.len()));
    let run = || {
        let mut ran = Vec::new();
        loop {
            let index = claim.fetch_add(1, Ordering::Relaxed);
            let Some(item) = items.get(index) else {
                return ran;
            };
            if index > stop.load(Ordering::Acquire) || (index != 0 && spawner.is_cancelled()) {
                return ran;
            }
            let attempt = spawner.attempt(policy, allowance, |work| map(work, item));
            let failed = attempt.refused
                || !matches!(attempt.result, Ok(Ok(_)))
                || attempt.stopped.is_some();
            let crossed = lock(&prefix).settle(index, attempt.spent, allowance);
            if let Some(at) = crossed.or(failed.then_some(index)) {
                stop.fetch_min(at, Ordering::AcqRel);
            }
            ran.push((index, attempt));
        }
    };
    let runs = thread::scope(|scope| {
        let handles: Vec<_> = (0..helpers).map(|_| scope.spawn(run)).collect();
        let mut runs = run();
        runs.extend(handles.into_iter().flat_map(joined));
        runs
    });
    let mut speculated: Vec<Option<Attempt<R, E>>> = (0..items.len()).map(|_| None).collect();
    for (index, attempt) in runs {
        // Every run claimed `index` through `items.get`, so the slot exists.
        if let Some(slot) = speculated.get_mut(index) {
            *slot = Some(attempt);
        }
    }
    speculated
}

/// The contiguous run of finished items from the first, and what it spent.
struct Prefix {
    spent: Vec<Option<WorkLedger>>,
    settled: usize,
    total: WorkLedger,
}

impl Prefix {
    fn new(items: usize) -> Self {
        Self {
            spent: vec![None; items],
            settled: 0,
            total: WorkLedger::default(),
        }
    }

    /// Records one finished item and returns the first item at which the
    /// settled prefix passes `allowance`, if it now does.
    fn settle(&mut self, index: usize, spent: WorkLedger, allowance: Allowance) -> Option<usize> {
        // Runs settle only indices they claimed below `items.len()`.
        if let Some(slot) = self.spent.get_mut(index) {
            *slot = Some(spent);
        }
        let mut crossed = None;
        while let Some(Some(spent)) = self.spent.get(self.settled) {
            // The same exact-sum check a serial run makes of this item
            // against what the items before it left.
            if crossed.is_none() && !allowance.admits_more(self.total, *spent) {
                crossed = Some(self.settled);
            }
            self.total = self.total.then(*spent);
            self.settled += 1;
        }
        crossed
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Joins a scoped thread, resuming its panic on this thread.
pub(crate) fn joined<T>(handle: thread::ScopedJoinHandle<'_, T>) -> T {
    handle
        .join()
        .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
}
