//! The worker and physical activity counters a top-level run shares with its
//! descendants and report, and the guards that hold a share of them.
//!
//! A top-level run takes its counters from this thread's vacated cells instead
//! of allocating them. A cell is vacated only when its last holder drops, so
//! nothing a finished run counted reaches a later one, and a reused cell is
//! reset whole to its fresh value before any run observes it.
use std::{
    cell::RefCell,
    sync::{
        atomic::{AtomicU64, AtomicUsize, Ordering},
        Arc,
    },
    thread::LocalKey,
};

#[derive(Default)]
pub(crate) struct WorkerActivity {
    pub(super) current: AtomicUsize,
    pub(super) peak: AtomicUsize,
}

#[derive(Debug, Default)]
pub(crate) struct PhysicalActivity {
    pub(super) current_memory: AtomicU64,
    pub(super) peak_memory: AtomicU64,
    pub(super) discarded_work: AtomicU64,
}

/// More vacated cells than this per thread are freed instead.
const VACATED_CELLS: usize = 32;

thread_local! {
    static WORKER_CELLS: RefCell<Vec<Arc<WorkerActivity>>> = const { RefCell::new(Vec::new()) };
    static PHYSICAL_CELLS: RefCell<Vec<Arc<PhysicalActivity>>> = const { RefCell::new(Vec::new()) };
}

/// Counters this thread can vacate and reuse.
pub(crate) trait Reusable: Default + Sized + 'static {
    fn vacated() -> &'static LocalKey<RefCell<Vec<Arc<Self>>>>;
}

impl Reusable for WorkerActivity {
    fn vacated() -> &'static LocalKey<RefCell<Vec<Arc<Self>>>> {
        &WORKER_CELLS
    }
}

impl Reusable for PhysicalActivity {
    fn vacated() -> &'static LocalKey<RefCell<Vec<Arc<Self>>>> {
        &PHYSICAL_CELLS
    }
}

/// One holder of shared counters; the last holder to drop vacates the cell.
pub(crate) struct ActivityCell<T: Reusable>(Arc<T>);

impl<T: Reusable> ActivityCell<T> {
    /// Fresh counters, in a vacated cell when this thread has one.
    pub(super) fn fresh() -> Self {
        let reused = T::vacated()
            .try_with(|cells| cells.borrow_mut().pop())
            .ok()
            .flatten()
            .and_then(|mut cell| {
                *Arc::get_mut(&mut cell)? = T::default();
                Some(cell)
            });
        Self(reused.unwrap_or_default())
    }

    /// A plain share for an owner outside the run's own holders.
    pub(super) fn share(&self) -> Arc<T> {
        Arc::clone(&self.0)
    }
}

impl<T: Reusable> From<Arc<T>> for ActivityCell<T> {
    fn from(cell: Arc<T>) -> Self {
        Self(cell)
    }
}

impl<T: Reusable> Clone for ActivityCell<T> {
    fn clone(&self) -> Self {
        Self(Arc::clone(&self.0))
    }
}

impl<T: Reusable> std::ops::Deref for ActivityCell<T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.0
    }
}

impl<T: Reusable> Drop for ActivityCell<T> {
    fn drop(&mut self) {
        // The sole holder: no other thread can reach the cell to share it.
        if Arc::strong_count(&self.0) != 1 || Arc::weak_count(&self.0) != 0 {
            return;
        }
        let _ = T::vacated().try_with(|cells| {
            if let Ok(mut cells) = cells.try_borrow_mut()
                && cells.len() < VACATED_CELLS
            {
                cells.push(Arc::clone(&self.0));
            }
        });
    }
}

impl<T: Reusable + std::fmt::Debug> std::fmt::Debug for ActivityCell<T> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(formatter)
    }
}

#[derive(Debug)]
pub(crate) struct MemoryActivityGuard(pub(super) ActivityCell<PhysicalActivity>, pub(super) u64);

impl MemoryActivityGuard {
    pub(crate) fn resize(&mut self, bytes: u64) -> Result<(), crate::MemoryLimitDenial> {
        if bytes >= self.1 {
            let added = bytes - self.1;
            let previous = {
                let mut held = self.0.current_memory.load(Ordering::Acquire);
                loop {
                    let Some(updated_value) = held.checked_add(added) else {
                        break Err(held);
                    };
                    match self.0.current_memory.compare_exchange_weak(
                        held,
                        updated_value,
                        Ordering::AcqRel,
                        Ordering::Acquire,
                    ) {
                        Ok(previous) => break Ok(previous),
                        Err(reloaded_value) => held = reloaded_value,
                    }
                }
            }
            .map_err(|charged| {
                crate::MemoryLimitDenial::overflow(added, charged, crate::MemoryLimitLevel::Process)
            })?;
            self.0
                .peak_memory
                .fetch_max(previous + added, Ordering::AcqRel);
        } else {
            self.0
                .current_memory
                .fetch_sub(self.1 - bytes, Ordering::AcqRel);
        }
        self.1 = bytes;
        Ok(())
    }
}

impl Drop for MemoryActivityGuard {
    fn drop(&mut self) {
        self.0.current_memory.fetch_sub(self.1, Ordering::AcqRel);
    }
}

pub(crate) struct WorkerActivityGuard(pub(super) ActivityCell<WorkerActivity>);

impl Drop for WorkerActivityGuard {
    fn drop(&mut self) {
        self.0.current.fetch_sub(1, Ordering::AcqRel);
    }
}

#[cfg(test)]
mod tests;
