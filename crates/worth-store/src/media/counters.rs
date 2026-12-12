//! Operation counters every media keeps for itself.
//!
//! The counters live inside the media and are bumped by each primitive
//! before it returns, so no layer above can perform a read or sync the
//! counters miss. Courts compare snapshots across workloads instead of
//! trusting counters a caller placed by hand.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use worth_id::usize_to_u64;

use crate::SyncStrength;

#[derive(Default)]
pub(crate) struct MediaCounters {
    reads: AtomicU64,
    read_bytes: AtomicU64,
    writes: AtomicU64,
    write_bytes: AtomicU64,
    full_syncs: AtomicU64,
    barrier_syncs: AtomicU64,
    namespace_syncs: AtomicU64,
    atomic_replaces: AtomicU64,
    truncations: AtomicU64,
    removals: AtomicU64,
}

impl MediaCounters {
    pub(crate) fn read(&self, bytes: usize) {
        self.reads.fetch_add(1, Ordering::Relaxed);
        self.read_bytes
            .fetch_add(usize_to_u64(bytes), Ordering::Relaxed);
    }

    pub(crate) fn write(&self, bytes: usize) {
        self.writes.fetch_add(1, Ordering::Relaxed);
        self.write_bytes
            .fetch_add(usize_to_u64(bytes), Ordering::Relaxed);
    }

    pub(crate) fn sync(&self, strength: SyncStrength) {
        match strength {
            SyncStrength::Full => self.full_syncs.fetch_add(1, Ordering::Relaxed),
            SyncStrength::Barrier => self.barrier_syncs.fetch_add(1, Ordering::Relaxed),
        };
    }

    pub(crate) fn namespace_sync(&self) {
        self.namespace_syncs.fetch_add(1, Ordering::Relaxed);
    }

    pub(crate) fn atomic_replace(&self, bytes: usize) {
        self.atomic_replaces.fetch_add(1, Ordering::Relaxed);
        self.write_bytes
            .fetch_add(usize_to_u64(bytes), Ordering::Relaxed);
    }

    pub(crate) fn truncation(&self) {
        self.truncations.fetch_add(1, Ordering::Relaxed);
    }

    pub(crate) fn removal(&self) {
        self.removals.fetch_add(1, Ordering::Relaxed);
    }
}

/// A cloneable live view of one media's counters.
#[derive(Clone)]
pub struct MediaCounterObserver {
    counters: Arc<MediaCounters>,
}

impl MediaCounterObserver {
    pub(crate) fn new(counters: Arc<MediaCounters>) -> Self {
        Self { counters }
    }

    /// The counters as of now.
    pub fn snapshot(&self) -> MediaCounterSnapshot {
        let c = &self.counters;
        let load = |counter: &AtomicU64| counter.load(Ordering::Relaxed);
        MediaCounterSnapshot {
            reads: load(&c.reads),
            read_bytes: load(&c.read_bytes),
            writes: load(&c.writes),
            write_bytes: load(&c.write_bytes),
            full_syncs: load(&c.full_syncs),
            barrier_syncs: load(&c.barrier_syncs),
            namespace_syncs: load(&c.namespace_syncs),
            atomic_replaces: load(&c.atomic_replaces),
            truncations: load(&c.truncations),
            removals: load(&c.removals),
        }
    }
}

impl std::fmt::Debug for MediaCounterObserver {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.snapshot().fmt(f)
    }
}

/// Media operations performed so far.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct MediaCounterSnapshot {
    pub reads: u64,
    pub read_bytes: u64,
    pub writes: u64,
    pub write_bytes: u64,
    pub full_syncs: u64,
    pub barrier_syncs: u64,
    pub namespace_syncs: u64,
    pub atomic_replaces: u64,
    pub truncations: u64,
    pub removals: u64,
}

impl MediaCounterSnapshot {
    /// File flushes of either strength, matching `MediaOp::Sync` fault plans.
    pub fn file_syncs(&self) -> u64 {
        self.full_syncs + self.barrier_syncs
    }

    /// Every flush: file syncs of either strength and namespace syncs.
    pub fn syncs(&self) -> u64 {
        self.file_syncs() + self.namespace_syncs
    }

    /// The operations performed between `earlier` and `self`.
    pub fn since(&self, earlier: &Self) -> Self {
        Self {
            reads: self.reads - earlier.reads,
            read_bytes: self.read_bytes - earlier.read_bytes,
            writes: self.writes - earlier.writes,
            write_bytes: self.write_bytes - earlier.write_bytes,
            full_syncs: self.full_syncs - earlier.full_syncs,
            barrier_syncs: self.barrier_syncs - earlier.barrier_syncs,
            namespace_syncs: self.namespace_syncs - earlier.namespace_syncs,
            atomic_replaces: self.atomic_replaces - earlier.atomic_replaces,
            truncations: self.truncations - earlier.truncations,
            removals: self.removals - earlier.removals,
        }
    }
}
