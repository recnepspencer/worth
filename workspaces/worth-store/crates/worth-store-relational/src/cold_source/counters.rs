//! Actual cold reads observed at the Store transport boundary.
use super::StoreColdSource;
use std::sync::atomic::Ordering;

/// Canonical transport/demand and member reads, including typed refusals.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RelationalStoreColdReadCounters {
    pub member_reads: u64,
    pub region_member_reads: u64,
    pub commit_reads: u64,
}

impl StoreColdSource {
    pub(crate) fn counters(&self) -> RelationalStoreColdReadCounters {
        RelationalStoreColdReadCounters {
            member_reads: self.member_reads.load(Ordering::Relaxed),
            region_member_reads: self.region_member_reads.load(Ordering::Relaxed),
            commit_reads: self.commit_reads.load(Ordering::Relaxed),
        }
    }
}
