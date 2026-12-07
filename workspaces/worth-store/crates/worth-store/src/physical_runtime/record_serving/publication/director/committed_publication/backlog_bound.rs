//! When the WAL-first committed backlog is due for publication: the soft
//! bound a background drainer (or, without one, the next commit) publishes
//! at, and the hard bound at which a commit publishes it itself.

use super::super::RecordPublicationDirector;

/// Soft: half the checkpoint memory limit of committed resident bytes, or
/// under half the dirty-frame ceiling left. Hard: the whole memory limit, or
/// under a quarter of the ceiling left.
#[derive(Clone, Copy)]
enum BacklogBound {
    Soft,
    Hard,
}

impl RecordPublicationDirector {
    /// Whether the next WAL-first commit publishes the backlog before its
    /// own WAL append, on its own worker. Inline, that is the soft bound;
    /// while a background drainer holds the delegation, only the hard bound,
    /// so a commit waits only when writers outrun the drain.
    pub(in crate::physical_runtime::record_serving::publication::director) fn committed_backlog_due(
        &self,
    ) -> bool {
        let bound = if self.root_owner.backlog_drain_delegated() {
            BacklogBound::Hard
        } else {
            BacklogBound::Soft
        };
        self.committed_backlog_reaches(bound)
    }

    /// Whether the backlog has reached the soft bound at which a background
    /// drainer publishes it.
    pub(in crate::physical_runtime) fn committed_backlog_drain_due(&self) -> bool {
        self.committed_backlog_reaches(BacklogBound::Soft)
    }

    /// Committed resident bytes against the checkpoint memory limit, and the
    /// pool's dirty-frame headroom against its ceiling. Bytes a publication
    /// in flight has taken still count: they stay resident until it ends.
    fn committed_backlog_reaches(&self, bound: BacklogBound) -> bool {
        let memory = self
            .durability
            .checkpoint_policy()
            .memory_limit()
            .get()
            .get();
        let (headroom, limit) = self.residency.dirty_frame_headroom();
        let (memory_share, headroom_share) = match bound {
            BacklogBound::Soft => (memory / 2, limit / 2),
            BacklogBound::Hard => (memory, limit / 4),
        };
        let (has_backlog, backlog_bytes) = self.root_owner.committed_backlog_state();
        has_backlog && (backlog_bytes >= memory_share || headroom < headroom_share)
    }
}
