use super::{budget::CacheBudget, FrameAddress, PhysicalFrameCache};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

/// Cache activity and resident payload bytes across all shards.
///
/// A snapshot samples independent counters. Once cache activity is quiescent,
/// all fields reflect completed operations. Invalidation is distinct from
/// capacity eviction, and retired frames remain resident until their last pin.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameCacheStats {
    pub capacity_bytes: u64,
    pub resident_bytes: u64,
    pub pinned_frames: u64,
    pub hits: u64,
    pub misses: u64,
    pub evictions: u64,
}

#[derive(Default)]
pub(super) struct CacheCounters {
    pub(super) pinned_frames: AtomicU64,
    pub(super) pin_leases: AtomicU64,
    pub(super) source_loads: AtomicU64,
    pub(super) eviction_candidate_inspections: AtomicU64,
    copy_operations: AtomicU64,
    copied_bytes: AtomicU64,
    maximum_copy_width: AtomicU64,
    pub(super) hits: AtomicU64,
    pub(super) misses: AtomicU64,
    pub(super) evictions: AtomicU64,
}

impl FrameCacheStats {
    pub(super) fn snapshot(budget: &CacheBudget, shards: &[CacheCounters]) -> Self {
        let mut total = Self {
            capacity_bytes: budget.capacity as u64,
            resident_bytes: budget.resident.load(Relaxed) as u64,
            pinned_frames: 0,
            hits: 0,
            misses: 0,
            evictions: 0,
        };
        for shard in shards {
            total.pinned_frames += shard.pinned_frames.load(Relaxed);
            total.hits = total.hits.wrapping_add(shard.hits.load(Relaxed));
            total.misses = total.misses.wrapping_add(shard.misses.load(Relaxed));
            total.evictions = total.evictions.wrapping_add(shard.evictions.load(Relaxed));
        }
        total
    }
}

/// Additional observations used by the Store residency surface.
pub(in crate::physical_runtime) struct FrameCacheActivity {
    pub(in crate::physical_runtime) stats: FrameCacheStats,
    pub(in crate::physical_runtime) peak_resident_bytes: u64,
    pub(in crate::physical_runtime) pin_leases: u64,
    pub(in crate::physical_runtime) source_loads: u64,
    pub(in crate::physical_runtime) eviction_candidate_inspections: u64,
    pub(in crate::physical_runtime) copy_operations: u64,
    pub(in crate::physical_runtime) copied_bytes: u64,
    pub(in crate::physical_runtime) maximum_copy_width: u64,
}

impl PhysicalFrameCache {
    pub(in crate::physical_runtime) fn activity(&self) -> FrameCacheActivity {
        let mut activity = FrameCacheActivity {
            stats: self.stats(),
            peak_resident_bytes: self.budget.peak_resident.load(Relaxed) as u64,
            pin_leases: 0,
            source_loads: 0,
            eviction_candidate_inspections: 0,
            copy_operations: 0,
            copied_bytes: 0,
            maximum_copy_width: 0,
        };
        for shard in &self.counters {
            activity.pin_leases += shard.pin_leases.load(Relaxed);
            activity.source_loads += shard.source_loads.load(Relaxed);
            activity.eviction_candidate_inspections +=
                shard.eviction_candidate_inspections.load(Relaxed);
            activity.copy_operations += shard.copy_operations.load(Relaxed);
            activity.copied_bytes += shard.copied_bytes.load(Relaxed);
            activity.maximum_copy_width = activity
                .maximum_copy_width
                .max(shard.maximum_copy_width.load(Relaxed));
        }
        activity
    }

    pub(in crate::physical_runtime) fn record_source_load(&self, address: FrameAddress) {
        self.shard(address)
            .counters
            .source_loads
            .fetch_add(1, Relaxed);
    }

    pub(in crate::physical_runtime) fn record_copy(&self, address: FrameAddress, len: usize) {
        let counters = self.shard(address).counters;
        counters.copy_operations.fetch_add(1, Relaxed);
        counters.copied_bytes.fetch_add(len as u64, Relaxed);
        counters.maximum_copy_width.fetch_max(len as u64, Relaxed);
    }
}
