//! Physical WAL bytes the last completed checkpoint covers, for cadence only.
//!
//! Journal payload bytes undercount the WAL a commit writes: framing, record
//! pages and the root projection grow the WAL several times faster than the
//! logical payload. Cadence therefore also compares the WAL bytes this Home has
//! written (appended this session plus the tail it reopened) with the total
//! when its last checkpoint completed. The total is taken after completion so
//! the checkpoint's own member and manifest writes never schedule another
//! checkpoint; commits that raced a checkpoint stay bounded by the journal
//! payload trigger. The value schedules work only and grants no coverage or
//! reclamation authority.
use super::HomeCheckpointOwner;
use worth_store::physical_runtime::ServingPhysicalRuntime;

/// WAL bytes this Home has written since it opened, reopened tail included.
fn written_wal_bytes(serving: &ServingPhysicalRuntime) -> u64 {
    serving
        .record_submission()
        .wal_observation()
        .map_or(0, |wal| {
            wal.appended_bytes().saturating_add(wal.reopened_bytes())
        })
}

impl HomeCheckpointOwner {
    /// A checkpoint completed: everything written so far is covered. A
    /// reopened Home starts at zero, so its reopened tail counts as uncovered.
    pub(in crate::checkpoint) fn cover_written_wal_bytes(&self, serving: &ServingPhysicalRuntime) {
        let written = written_wal_bytes(serving);
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        state.covered_wal_bytes = state.covered_wal_bytes.max(written);
    }

    /// WAL bytes written past what the last completed checkpoint covers.
    pub(in crate::checkpoint) fn uncovered_wal_bytes(
        &self,
        serving: &ServingPhysicalRuntime,
    ) -> u64 {
        let written = written_wal_bytes(serving);
        let covered = self
            .state
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .covered_wal_bytes;
        written.saturating_sub(covered)
    }
}
