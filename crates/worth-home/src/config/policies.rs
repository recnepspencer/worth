//! Operational limits for one open Home.
use std::num::NonZeroUsize;
use worth_relational::MemoSweepLimits;
use worth_signal::TickSpan;
use worth_store::ReclaimLimits;

/// Queue and journal retention. Wake-only signals still coalesce.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DeliveryPolicy {
    pub live_capacity: NonZeroUsize,
    pub change_window_bytes: u64,
    pub recent_steps: usize,
    pub reconciliation: NonZeroUsize,
    pub posture: NonZeroUsize,
    pub transactions: NonZeroUsize,
    pub revisions: NonZeroUsize,
    pub live_retry_initial: TickSpan,
    pub live_retry_cap: TickSpan,
}

impl Default for DeliveryPolicy {
    fn default() -> Self {
        Self {
            live_capacity: NonZeroUsize::MIN.saturating_add(255),
            change_window_bytes: 1 << 20,
            recent_steps: 256,
            reconciliation: NonZeroUsize::MIN.saturating_add(15),
            posture: NonZeroUsize::MIN.saturating_add(63),
            transactions: NonZeroUsize::MIN.saturating_add(1023),
            revisions: NonZeroUsize::MIN.saturating_add(15),
            live_retry_initial: TickSpan::from_millis(1).unwrap_or(TickSpan::ONE),
            live_retry_cap: TickSpan::from_secs(1).unwrap_or(TickSpan::ONE),
        }
    }
}

impl DeliveryPolicy {
    /// Direct engine subscriptions have a smaller default live queue
    /// than application hosts. Other retention limits are identical.
    pub(crate) fn compact() -> Self {
        Self {
            live_capacity: NonZeroUsize::MIN.saturating_add(63),
            ..Self::default()
        }
    }

    pub fn server() -> Self {
        Self {
            live_capacity: NonZeroUsize::MIN.saturating_add(1023),
            ..Self::default()
        }
    }
}

/// One pass per maintenance turn. Backlogs yield between passes.
/// Upload custody uses wall time from creation.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MaintenancePolicy {
    pub cadence: TickSpan,
    pub continuation: TickSpan,
    pub memos: MemoSweepLimits,
    pub expired_records: NonZeroUsize,
    pub blobs: ReclaimLimits,
    pub upload_custody: TickSpan,
    pub expired_uploads: NonZeroUsize,
}

impl Default for MaintenancePolicy {
    fn default() -> Self {
        Self {
            cadence: TickSpan::from_secs(60).unwrap_or(TickSpan::ONE),
            continuation: TickSpan::from_millis(1).unwrap_or(TickSpan::ONE),
            memos: MemoSweepLimits::new(1024, 4096),
            expired_records: NonZeroUsize::MIN.saturating_add(255),
            blobs: ReclaimLimits::new(64, 4 * 1024 * 1024),
            upload_custody: TickSpan::from_secs(24 * 60 * 60).unwrap_or(TickSpan::ONE),
            expired_uploads: NonZeroUsize::MIN.saturating_add(63),
        }
    }
}

/// Catch-up limit per schedule and backoff for failed Home work turns.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SchedulePolicy {
    pub catch_up: NonZeroUsize,
    pub retry: TickSpan,
}

impl Default for SchedulePolicy {
    fn default() -> Self {
        Self {
            catch_up: NonZeroUsize::MIN.saturating_add(1023),
            retry: TickSpan::from_millis(250).unwrap_or(TickSpan::ONE),
        }
    }
}
