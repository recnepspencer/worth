//! Work counters belong to the installed producer, across its branch forks.
use std::sync::atomic::{AtomicU64, Ordering};

/// What settling one producer's rows took. It counts hidden rows too, so
/// only an operator reads it.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct SettledWork {
    /// Steps reached, or pairs that met.
    pub joined: u64,
    /// Runs of the `decide` callback.
    pub executions: u64,
    /// Pair callback evaluations run for dynamic keyed pair child nodes.
    pub pair_evaluations: u64,
    /// Reads repeated by child nodes that ran although no input of their own
    /// had moved since they last settled, as a sibling's edit would make them
    /// if a pair or step were not a node of its own.
    pub replayed_sibling_reads: u64,
    /// Rows that left because their path or pair did.
    pub retracted: u64,
    /// Runs that decided what the run before them had.
    pub early_cutoffs: u64,
    pub undecided: u64,
}
pub type PathStats = SettledWork;
pub type PairStats = SettledWork;

#[derive(Default)]
pub(crate) struct WorkMeter {
    joined: AtomicU64,
    executions: AtomicU64,
    pair_evaluations: AtomicU64,
    replayed_sibling_reads: AtomicU64,
    retracted: AtomicU64,
    early_cutoffs: AtomicU64,
    undecided: AtomicU64,
}
impl WorkMeter {
    pub(crate) fn add(&self, work: SettledWork) {
        self.joined.fetch_add(work.joined, Ordering::Relaxed);
        self.executions
            .fetch_add(work.executions, Ordering::Relaxed);
        self.pair_evaluations
            .fetch_add(work.pair_evaluations, Ordering::Relaxed);
        self.retracted.fetch_add(work.retracted, Ordering::Relaxed);
        self.early_cutoffs
            .fetch_add(work.early_cutoffs, Ordering::Relaxed);
        self.undecided.fetch_add(work.undecided, Ordering::Relaxed);
    }
    /// Counts one canonical child evaluation, as settlement observed it.
    pub(crate) fn settled(&self, equal: bool, repeated: u64) {
        self.early_cutoffs
            .fetch_add(u64::from(equal), Ordering::Relaxed);
        self.replayed_sibling_reads
            .fetch_add(repeated, Ordering::Relaxed);
    }
    pub(crate) fn add_retracted(&self, count: u64) {
        self.retracted.fetch_add(count, Ordering::Relaxed);
    }
    pub(crate) fn read(&self) -> SettledWork {
        SettledWork {
            joined: self.joined.load(Ordering::Relaxed),
            executions: self.executions.load(Ordering::Relaxed),
            pair_evaluations: self.pair_evaluations.load(Ordering::Relaxed),
            replayed_sibling_reads: self.replayed_sibling_reads.load(Ordering::Relaxed),
            retracted: self.retracted.load(Ordering::Relaxed),
            early_cutoffs: self.early_cutoffs.load(Ordering::Relaxed),
            undecided: self.undecided.load(Ordering::Relaxed),
        }
    }
}
