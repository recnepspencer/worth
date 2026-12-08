//! Ordered map, reduce and fork-join: speculative in parallel, settled serially.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use std::thread;

use crate::budget::{ExecutionBudget, ExecutionRequestPolicy, WorkLedger};
use crate::work::{Attempt, Spawner, Work};
use crate::Error;

const SERIAL: ExecutionRequestPolicy = ExecutionRequestPolicy::Serial;

impl Work {
    /// Applies `map` to every item and returns the results in item order.
    ///
    /// Each item runs under a serial child of this work. The first item, in
    /// item order, that fails decides the error, and the ledger holds exactly
    /// the charges of the items a serial run would have run.
    pub fn map_ordered<T, R, E, F>(&self, items: &[T], map: F) -> Result<Vec<R>, E>
    where
        T: Sync,
        R: Send,
        E: From<Error> + Send,
        F: Fn(&Work, &T) -> Result<R, E> + Sync,
    {
        let workers = self.policy().max_workers().get().min(items.len());
        let mut speculated = if workers > 1 {
            speculate(items, &map, workers, self.remaining(), &self.spawner())
        } else {
            Vec::new()
        };
        let mut spent = WorkLedger::default();
        let mut results = Vec::with_capacity(items.len());
        for (index, item) in items.iter().enumerate() {
            if let Err(cancelled) = self.checkpoint() {
                self.absorb(spent);
                return Err(cancelled.into());
            }
            let allowance = self.remaining().after(spent);
            let attempt = match speculated.get_mut(index).and_then(Option::take) {
                Some(attempt) if attempt.holds_under(allowance) => attempt,
                _ => self
                    .spawner()
                    .attempt(SERIAL, allowance, |work| map(work, item)),
            };
            spent = spent.combined(attempt.spent);
            match attempt.result {
                Ok(result) => results.push(result),
                Err(error) => {
                    self.absorb(spent);
                    return Err(error);
                }
            }
        }
        self.absorb(spent);
        Ok(results)
    }

    /// Combines the items pairwise, level by level, in a tree whose shape
    /// depends only on how many items there are.
    pub fn reduce<R, E, F>(&self, items: Vec<R>, combine: F) -> Result<Option<R>, E>
    where
        R: Send + Sync,
        E: From<Error> + Send,
        F: Fn(&Work, &R, &R) -> Result<R, E> + Sync,
    {
        let mut level = items;
        while level.len() > 1 {
            let pairs: Vec<usize> = (0..level.len() / 2).collect();
            let mut next = self.map_ordered(&pairs, |work, &pair| {
                combine(work, &level[2 * pair], &level[2 * pair + 1])
            })?;
            if level.len() % 2 == 1 {
                next.extend(level.pop());
            }
            level = next;
        }
        Ok(level.pop())
    }

    /// Runs `left`, then `right`, each under a child of this work, and returns
    /// both results. Under a parallel policy `right` starts at once.
    pub fn fork_join<A, B, E, FA, FB>(&self, left: FA, right: FB) -> Result<(A, B), E>
    where
        A: Send,
        B: Send,
        E: From<Error> + Send,
        FA: Fn(&Work) -> Result<A, E> + Sync,
        FB: Fn(&Work) -> Result<B, E> + Sync,
    {
        self.checkpoint()?;
        let (policy, allowance, spawner) = (self.policy(), self.remaining(), self.spawner());
        let (left_attempt, speculated) = if policy.max_workers().get() > 1 {
            thread::scope(|scope| {
                let right = scope.spawn(|| spawner.attempt(policy, allowance, &right));
                let left = spawner.attempt(policy, allowance, &left);
                (left, Some(joined(right)))
            })
        } else {
            (spawner.attempt(policy, allowance, &left), None)
        };
        self.absorb(left_attempt.spent);
        let left = left_attempt.result?;
        self.checkpoint()?;
        let allowance = self.remaining();
        let right_attempt = match speculated {
            Some(attempt) if attempt.holds_under(allowance) => attempt,
            _ => spawner.attempt(policy, allowance, &right),
        };
        self.absorb(right_attempt.spent);
        Ok((left, right_attempt.result?))
    }
}

/// Runs items on `workers` threads, claiming them in item order, until one
/// fails, the settled prefix passes `allowance`, or the request is cancelled.
fn speculate<T, R, E, F>(
    items: &[T],
    map: &F,
    workers: usize,
    allowance: ExecutionBudget,
    spawner: &Spawner,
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
    let runs = thread::scope(|scope| {
        let handles: Vec<_> = (0..workers)
            .map(|_| {
                scope.spawn(|| {
                    let mut ran = Vec::new();
                    loop {
                        let index = claim.fetch_add(1, Ordering::Relaxed);
                        if index >= items.len()
                            || index > stop.load(Ordering::Acquire)
                            || spawner.is_cancelled()
                        {
                            return ran;
                        }
                        let item = &items[index];
                        let attempt = spawner.attempt(SERIAL, allowance, |work| map(work, item));
                        let failed = attempt.refused || attempt.result.is_err();
                        let crossed = lock(&prefix).settle(index, attempt.spent, allowance);
                        if let Some(at) = crossed.or(failed.then_some(index)) {
                            stop.fetch_min(at, Ordering::AcqRel);
                        }
                        ran.push((index, attempt));
                    }
                })
            })
            .collect();
        handles.into_iter().flat_map(joined).collect::<Vec<_>>()
    });
    let mut speculated: Vec<Option<Attempt<R, E>>> = (0..items.len()).map(|_| None).collect();
    for (index, attempt) in runs {
        speculated[index] = Some(attempt);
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
    fn settle(
        &mut self,
        index: usize,
        spent: WorkLedger,
        allowance: ExecutionBudget,
    ) -> Option<usize> {
        self.spent[index] = Some(spent);
        let mut crossed = None;
        while let Some(Some(spent)) = self.spent.get(self.settled) {
            self.total = self.total.combined(*spent);
            if crossed.is_none() && !allowance.admits(self.total) {
                crossed = Some(self.settled);
            }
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
fn joined<T>(handle: thread::ScopedJoinHandle<'_, T>) -> T {
    handle
        .join()
        .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
}
