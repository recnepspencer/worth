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
    pub(super) resident_bytes: AtomicU64,
    pub(super) pinned_frames: AtomicU64,
    pub(super) hits: AtomicU64,
    pub(super) misses: AtomicU64,
    pub(super) evictions: AtomicU64,
}

impl FrameCacheStats {
    pub(super) fn snapshot(capacity_bytes: usize, shards: &[CacheCounters]) -> Self {
        let mut total = Self {
            capacity_bytes: capacity_bytes as u64,
            resident_bytes: 0,
            pinned_frames: 0,
            hits: 0,
            misses: 0,
            evictions: 0,
        };
        for shard in shards {
            total.resident_bytes += shard.resident_bytes.load(Relaxed);
            total.pinned_frames += shard.pinned_frames.load(Relaxed);
            total.hits = total.hits.wrapping_add(shard.hits.load(Relaxed));
            total.misses = total.misses.wrapping_add(shard.misses.load(Relaxed));
            total.evictions = total.evictions.wrapping_add(shard.evictions.load(Relaxed));
        }
        total
    }
}
