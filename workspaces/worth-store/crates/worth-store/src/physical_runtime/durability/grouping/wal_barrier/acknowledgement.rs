//! The WAL barrier one foreground group waits for under the declared
//! [`StoreCommitDurability`], and the exact [`AchievedDurability`] it reports.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

use worth_store_physical_backend::{ArtifactTreeFile, SyncStrength};

use crate::physical_runtime::{AchievedDurability, PhysicalWalBarrierScope, StoreCommitDurability};

/// One group's acknowledgement: the WAL flush it waits for, if any, and the
/// crash class the acknowledged commit then survives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::physical_runtime) struct WalGroupAcknowledgement {
    flush: Option<SyncStrength>,
    achieved: AchievedDurability,
}

impl WalGroupAcknowledgement {
    /// A full flush: the commit survives power loss.
    pub(in crate::physical_runtime) const FULL: Self = Self {
        flush: Some(SyncStrength::Full),
        achieved: AchievedDurability::PowerLossDurable,
    };

    /// `ordinal` counts foreground groups from one; `CheckpointSync` fully
    /// flushes every `interval`-th group and acknowledges the rest at the
    /// WAL write. A barrier claims ordering only where it is weaker than a
    /// full flush; elsewhere it is a full flush and reports power loss.
    pub(in crate::physical_runtime) fn select(
        policy: StoreCommitDurability,
        barrier_weaker_than_full: bool,
        ordinal: u64,
    ) -> Self {
        match policy {
            StoreCommitDurability::StrictFullSync => Self::FULL,
            StoreCommitDurability::BarrierSync => Self {
                flush: Some(SyncStrength::Barrier),
                achieved: if barrier_weaker_than_full {
                    AchievedDurability::OrderedCrashDurable
                } else {
                    AchievedDurability::PowerLossDurable
                },
            },
            StoreCommitDurability::CheckpointSync { interval } => {
                if ordinal.is_multiple_of(interval.get()) {
                    Self::FULL
                } else {
                    Self {
                        flush: None,
                        achieved: AchievedDurability::ProcessCrashDurable,
                    }
                }
            }
        }
    }

    pub(in crate::physical_runtime) const fn flush(self) -> Option<SyncStrength> {
        self.flush
    }

    pub(in crate::physical_runtime) const fn achieved(self) -> AchievedDurability {
        self.achieved
    }

    pub(super) const fn tag(self) -> u8 {
        match self.flush {
            None => 0,
            Some(SyncStrength::Barrier) => 1,
            Some(SyncStrength::Full) => 2,
        }
    }
}

/// WAL bytes acknowledged without a full flush. A later full flush of the
/// same segment covers them; a group in another segment first fully flushes
/// them, so recovery never sees a later segment without its predecessor.
#[derive(Clone)]
pub(super) struct UnflushedWalTail {
    pub(super) artifact: ArtifactTreeFile,
    pub(super) segment: u64,
    pub(super) generation: u64,
    pub(super) lsn_start: u64,
    pub(super) lsn_end_exclusive: u64,
    pub(super) append_offset: u64,
    pub(super) append_end_exclusive: u64,
}

impl UnflushedWalTail {
    pub(super) fn scope(&self) -> Option<PhysicalWalBarrierScope> {
        let identity = |label: &[u8]| -> [u8; 32] {
            use sha2::{Digest, Sha256};
            let mut digest = Sha256::new();
            digest.update(b"worth.store.physical.wal-unflushed-tail.v1");
            digest.update(label);
            for value in [
                self.segment,
                self.generation,
                self.lsn_start,
                self.lsn_end_exclusive,
                self.append_offset,
                self.append_end_exclusive,
            ] {
                digest.update(value.to_le_bytes());
            }
            digest.finalize().into()
        };
        PhysicalWalBarrierScope::new(
            identity(b"group"),
            identity(b"member"),
            1,
            self.segment,
            self.generation,
            self.lsn_start,
            self.lsn_end_exclusive,
            self.append_offset,
            self.append_end_exclusive.checked_sub(self.append_offset)?,
        )
    }

    pub(super) fn binding_digest(&self) -> [u8; 32] {
        use sha2::{Digest, Sha256};
        let mut digest = Sha256::new();
        digest.update(b"worth.store.physical.wal-unflushed-tail-binding.v1");
        for value in [self.segment, self.lsn_start, self.lsn_end_exclusive] {
            digest.update(value.to_le_bytes());
        }
        digest.finalize().into()
    }
}

/// The group ordinal and unflushed tail shared by every clone of one port.
#[derive(Default)]
pub(super) struct CommitDurabilityCadence {
    groups: AtomicU64,
    unflushed: Mutex<Option<UnflushedWalTail>>,
}

impl CommitDurabilityCadence {
    pub(super) fn next_ordinal(&self) -> u64 {
        self.groups.fetch_add(1, Ordering::AcqRel).saturating_add(1)
    }

    pub(super) fn unflushed(&self) -> Option<UnflushedWalTail> {
        self.lock().clone()
    }

    /// Extends the tail with one group acknowledged at the WAL write.
    pub(super) fn note_unflushed(&self, written: UnflushedWalTail) {
        let mut tail = self.lock();
        *tail = Some(match tail.take() {
            Some(prior) if prior.segment == written.segment => UnflushedWalTail {
                lsn_end_exclusive: written.lsn_end_exclusive,
                append_end_exclusive: written.append_end_exclusive,
                ..prior
            },
            _ => written,
        });
    }

    /// A full flush of `segment` through `flushed_end` (exclusive LSN)
    /// covers the tail only when the tail ends there or earlier. A group
    /// noted after the flush was issued keeps the whole tail charged; a
    /// later full flush covers it again, so no byte is dropped unflushed.
    pub(super) fn note_full_flush(&self, segment: u64, flushed_end: u64) {
        let mut tail = self.lock();
        if tail
            .as_ref()
            .is_some_and(|tail| tail.segment == segment && tail.lsn_end_exclusive <= flushed_end)
        {
            *tail = None;
        }
    }

    /// Records one completed group barrier: a flush that reached power-loss
    /// durability covers the tail; any weaker one (an unflushed write, or a
    /// barrier weaker than a full flush) leaves its bytes for the next full
    /// flush, which checkpoint publication and a segment rollover issue.
    pub(super) fn note_barrier(
        &self,
        acknowledgement: WalGroupAcknowledgement,
        written: UnflushedWalTail,
    ) {
        if acknowledgement.achieved() == AchievedDurability::PowerLossDurable {
            self.note_full_flush(written.segment, written.lsn_end_exclusive);
        } else {
            self.note_unflushed(written);
        }
    }

    /// The unflushed tail a group in `segment` must fully flush first: one
    /// left in an earlier segment.
    pub(super) fn tail_before_segment(&self, segment: u64) -> Option<UnflushedWalTail> {
        self.unflushed().filter(|tail| tail.segment != segment)
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Option<UnflushedWalTail>> {
        self.unflushed
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

#[cfg(test)]
mod tests {
    use super::{CommitDurabilityCadence, UnflushedWalTail, WalGroupAcknowledgement};
    use crate::physical_runtime::{AchievedDurability, StoreCommitDurability};
    use std::num::NonZeroU64;
    use worth_store_physical_backend::{ArtifactTreeDirectory, SyncStrength};

    fn written(segment: u64, lsn_start: u64, lsn_end_exclusive: u64) -> UnflushedWalTail {
        UnflushedWalTail {
            artifact: ArtifactTreeDirectory::families()
                .file("wal-segment")
                .expect("a portable test name"),
            segment,
            generation: 1,
            lsn_start,
            lsn_end_exclusive,
            append_offset: lsn_start * 8,
            append_end_exclusive: lsn_end_exclusive * 8,
        }
    }

    fn charged(cadence: &CommitDurabilityCadence) -> Option<(u64, u64, u64)> {
        cadence
            .unflushed()
            .map(|tail| (tail.segment, tail.lsn_start, tail.lsn_end_exclusive))
    }

    #[test]
    fn a_barrier_weaker_than_a_full_flush_leaves_its_bytes_for_the_next_full_flush() {
        let cadence = CommitDurabilityCadence::default();
        let ordered = WalGroupAcknowledgement::select(StoreCommitDurability::BarrierSync, true, 1);
        assert_eq!(ordered.flush(), Some(SyncStrength::Barrier));
        cadence.note_barrier(ordered, written(4, 10, 20));
        cadence.note_barrier(ordered, written(4, 20, 30));
        // Checkpoint publication fully flushes exactly this tail.
        assert_eq!(charged(&cadence), Some((4, 10, 30)));
        // A group in the next segment first fully flushes the previous one.
        assert_eq!(
            cadence.tail_before_segment(5).map(|tail| tail.segment),
            Some(4)
        );
        assert!(cadence.tail_before_segment(4).is_none());
        // Where the barrier is a full flush it covers the tail itself.
        let flushed = WalGroupAcknowledgement::select(StoreCommitDurability::BarrierSync, false, 2);
        cadence.note_barrier(flushed, written(4, 30, 40));
        assert_eq!(charged(&cadence), None);
    }

    #[test]
    fn a_full_flush_covers_the_tail_only_through_the_lsn_it_flushed() {
        let cadence = CommitDurabilityCadence::default();
        cadence.note_unflushed(written(2, 0, 10));
        cadence.note_unflushed(written(2, 10, 25));
        // A full flush issued before the second group was charged.
        cadence.note_full_flush(2, 10);
        assert_eq!(charged(&cadence), Some((2, 0, 25)));
        // A full flush of another segment covers nothing here.
        cadence.note_full_flush(3, 100);
        assert_eq!(charged(&cadence), Some((2, 0, 25)));
        cadence.note_full_flush(2, 25);
        assert_eq!(charged(&cadence), None);
    }

    #[test]
    fn each_commit_policy_reports_the_crash_class_its_barrier_reaches() {
        let full = WalGroupAcknowledgement::select(StoreCommitDurability::StrictFullSync, true, 7);
        assert_eq!(full.achieved(), AchievedDurability::PowerLossDurable);
        let ordered = WalGroupAcknowledgement::select(StoreCommitDurability::BarrierSync, true, 1);
        assert_eq!(ordered.achieved(), AchievedDurability::OrderedCrashDurable);
        let flushed = WalGroupAcknowledgement::select(StoreCommitDurability::BarrierSync, false, 1);
        assert_eq!(flushed.achieved(), AchievedDurability::PowerLossDurable);
        let interval = StoreCommitDurability::CheckpointSync {
            interval: NonZeroU64::new(3).unwrap(),
        };
        let achieved = (1..=6)
            .map(|ordinal| WalGroupAcknowledgement::select(interval, true, ordinal).achieved())
            .collect::<Vec<_>>();
        assert_eq!(
            achieved,
            [
                AchievedDurability::ProcessCrashDurable,
                AchievedDurability::ProcessCrashDurable,
                AchievedDurability::PowerLossDurable,
                AchievedDurability::ProcessCrashDurable,
                AchievedDurability::ProcessCrashDurable,
                AchievedDurability::PowerLossDurable,
            ]
        );
    }
}
