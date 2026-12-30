//! Counters exist only for selections requested by the operator. The key
//! never escapes and retains neither inputs nor field values.
use std::collections::BTreeMap;
use worth_id::CommitId;

/// Structural work since the operator first sampled this selection.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ProducerStats {
    /// Completed canonical producer callbacks or memo callback invocations. Replays contribute no executions.
    pub executions: u64,
    /// Distinct occupied addresses examined during membership changes.
    pub group_key_visits: u64,
    /// Settled outputs equal to their previous value.
    pub early_cutoffs: u64,
    /// Disjoint spatial regions or memo hits across commits.
    pub footprint_skips: u64,
    /// Spatial grid candidates before rank and exact overlap checks.
    pub probe_candidates: u64,
    /// Spatial rows returned after rank and exact overlap checks.
    pub probe_hits: u64,
    /// Full-branch directory scans executed to rebuild the footprint index.
    pub footprint_directory_scans: u64,
    /// Released reusable answers, including persisted and coalesced hits.
    pub memo_hits: u64,
    /// Reusable requests that invoked the callback.
    pub memo_misses: u64,
}

impl ProducerStats {
    /// Difference between successive samples of one selection.
    pub fn since(self, before: Self) -> Self {
        Self {
            executions: self.executions.saturating_sub(before.executions),
            group_key_visits: self
                .group_key_visits
                .saturating_sub(before.group_key_visits),
            early_cutoffs: self.early_cutoffs.saturating_sub(before.early_cutoffs),
            footprint_skips: self.footprint_skips.saturating_sub(before.footprint_skips),
            probe_candidates: self
                .probe_candidates
                .saturating_sub(before.probe_candidates),
            probe_hits: self.probe_hits.saturating_sub(before.probe_hits),
            footprint_directory_scans: self
                .footprint_directory_scans
                .saturating_sub(before.footprint_directory_scans),
            memo_hits: self.memo_hits.saturating_sub(before.memo_hits),
            memo_misses: self.memo_misses.saturating_sub(before.memo_misses),
        }
    }
}

pub(crate) type Selection = (&'static str, [u8; 32], CommitId, Option<[u8; 32]>);
pub(crate) type Samples = BTreeMap<Selection, ProducerStats>;

pub use worth_home::ReadingStats;
