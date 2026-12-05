use std::num::{NonZeroU64, NonZeroUsize};

/// The bounds of one WAL group commit cohort.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WalGroupCommitPolicy {
    /// Most bundles one cohort carries, and most bundles queued behind a
    /// leader. A bundle arriving at a full queue waits for room within its
    /// own deadline and then refuses before any effect.
    pub max_batch_bundles: NonZeroUsize,
    /// Most owner payload bytes one cohort carries. One cohort is also one
    /// record batch, bounded by its entries, journals and framed bytes; a
    /// member past those bounds leads or joins the next cohort instead.
    pub max_batch_bytes: NonZeroU64,
    /// How long a leader that took the writer waits for followers before
    /// planning. Zero: an uncontended bundle never waits for company.
    pub max_leader_linger_us: u32,
}

impl WalGroupCommitPolicy {
    /// One bundle per cohort: every bundle pays its own WAL member and barrier.
    pub const UNGROUPED: Self = Self {
        max_batch_bundles: NonZeroUsize::MIN,
        max_batch_bytes: NonZeroU64::MAX,
        max_leader_linger_us: 0,
    };
}

impl Default for WalGroupCommitPolicy {
    fn default() -> Self {
        Self {
            max_batch_bundles: NonZeroUsize::new(32).expect("nonzero"),
            max_batch_bytes: NonZeroU64::new(4 << 20).expect("nonzero"),
            max_leader_linger_us: 0,
        }
    }
}
