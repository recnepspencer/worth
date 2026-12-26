//! Work counters belong to the installed producer, across its branch forks.
use std::sync::atomic::{AtomicU64, Ordering};

// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PathStats {
    pub joined: u64,
    pub executions: u64,
    pub retracted: u64,
    pub early_cutoffs: u64,
    pub undecided: u64,
}

#[derive(Default)]
pub(crate) struct PathMeter {
    joined: AtomicU64,
    executions: AtomicU64,
    retracted: AtomicU64,
    early_cutoffs: AtomicU64,
    undecided: AtomicU64,
}
impl PathMeter {
    pub(crate) fn add(&self, work: PathStats) {
        self.joined.fetch_add(work.joined, Ordering::Relaxed);
        self.executions
            .fetch_add(work.executions, Ordering::Relaxed);
        self.retracted.fetch_add(work.retracted, Ordering::Relaxed);
        self.early_cutoffs
            .fetch_add(work.early_cutoffs, Ordering::Relaxed);
        self.undecided.fetch_add(work.undecided, Ordering::Relaxed);
    }
    pub(crate) fn read(&self) -> PathStats {
        PathStats {
            joined: self.joined.load(Ordering::Relaxed),
            executions: self.executions.load(Ordering::Relaxed),
            retracted: self.retracted.load(Ordering::Relaxed),
            early_cutoffs: self.early_cutoffs.load(Ordering::Relaxed),
            undecided: self.undecided.load(Ordering::Relaxed),
        }
    }
}
