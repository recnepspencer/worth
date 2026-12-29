//! `SharedCachePool`: the cache of page frames and decoded nodes, shareable
//! across homes.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use worth_id::{usize_to_u64, HomeId, NonEmpty};

use crate::cache::decoded::Evicted;
use crate::cache::entry::{FrameKey, NewFrame};
use crate::cache::shard::Shard;
use crate::{Error, StorageBudgetEnvelope, StorageRequest, StorageUsage};

/// A cache of independently locked two-tier CLOCK shards holding page
/// frames keyed by `(HomeId, page slot)`, and beside them the nodes each
/// [`crate::DecodedCache`] decoded from those pages. Frames and nodes share
/// one ceiling, `cache_bytes`, and one eviction policy.
///
/// Every store gets a private pool by default. Pass one pool to many stores
/// (`StoreConfig::with_cache_pool`) and a thousand tenant homes in one process
/// share one memory budget instead of a thousand: frames of different homes
/// never collide, and the envelope bounds them all.
///
/// Each open store sharing a pool must have its own `HomeId`. Frames are
/// keyed by home, and opening a store first drops every frame of its home
/// (an earlier, crashed open's leftovers), so a second live handle on the
/// same home and pool would lose its unwritten frames.
#[derive(Clone)]
pub struct SharedCachePool {
    inner: Arc<PoolInner>,
}

struct PoolInner {
    envelope: StorageBudgetEnvelope,
    slice: StorageBudgetEnvelope,
    shards: NonEmpty<Mutex<Shard>>,
    pinned: Mutex<u64>,
    decoded_caches: AtomicU64,
}

/// A snapshot of the cache's occupancy and behaviour.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct CacheStats {
    pub frames: usize,
    /// Bytes of page frames. With `decoded_bytes`, at most `cache_bytes`.
    pub resident_bytes: u64,
    /// Bytes of decoded nodes, over every home of the pool.
    pub decoded_bytes: u64,
    pub pinned_bytes: u64,
    pub dirty_bytes: u64,
    pub hits: u64,
    pub misses: u64,
    pub evictions: u64,
    /// Admissions refused because a shard held nothing evictable.
    pub saturations: u64,
    /// The most probes any single admission spent.
    pub max_probes: usize,
    /// The most frames any shard held at the time of the snapshot.
    pub max_shard_frames: usize,
}

impl SharedCachePool {
    pub fn new(envelope: StorageBudgetEnvelope) -> Self {
        let shards = NonEmpty::new(
            Mutex::new(Shard::new(0)),
            (1..envelope.shard_count())
                .map(|id| Mutex::new(Shard::new(id)))
                .collect(),
        );
        Self {
            inner: Arc::new(PoolInner {
                envelope,
                slice: envelope.for_shard(),
                shards,
                pinned: Mutex::new(0),
                decoded_caches: AtomicU64::new(0),
            }),
        }
    }

    pub fn envelope(&self) -> StorageBudgetEnvelope {
        self.inner.envelope
    }

    pub fn shard_count(&self) -> usize {
        self.inner.shards.len()
    }

    pub(super) fn shard_envelope(&self) -> StorageBudgetEnvelope {
        self.inner.slice
    }

    /// The shard a home's page slot lives in: a fixed FNV-1a mix of the
    /// home and slot, so the placement never depends on process or thread
    /// state.
    pub fn shard_of(&self, home: HomeId, slot: u64) -> usize {
        shard_index(home, slot, self.shard_count())
    }

    pub fn stats(&self) -> CacheStats {
        let mut stats = CacheStats {
            pinned_bytes: *self.pinned(),
            ..CacheStats::default()
        };
        for shard in &self.inner.shards {
            let shard = lock(shard);
            stats.frames += shard.frames;
            stats.resident_bytes += shard.resident;
            stats.decoded_bytes += shard.decoded;
            stats.dirty_bytes += shard.dirty;
            stats.hits += shard.counters.hits;
            stats.misses += shard.counters.misses;
            stats.evictions += shard.counters.evictions;
            stats.saturations += shard.counters.saturations;
            stats.max_probes = stats.max_probes.max(shard.counters.max_probes);
            stats.max_shard_frames = stats.max_shard_frames.max(shard.frames);
        }
        stats
    }

    fn pinned(&self) -> MutexGuard<'_, u64> {
        lock(&self.inner.pinned)
    }

    /// An id no other decoded cache of this pool has had.
    pub(super) fn next_decoded_cache(&self) -> u64 {
        self.inner.decoded_caches.fetch_add(1, Ordering::Relaxed)
    }

    fn shard(&self, key: FrameKey) -> MutexGuard<'_, Shard> {
        self.shard_for(key.home, key.slot)
    }

    /// The shard a page slot's frame and decoded nodes live in.
    pub(super) fn shard_for(&self, home: HomeId, slot: u64) -> MutexGuard<'_, Shard> {
        let (first, rest) = self.inner.shards.split_first();
        let index = self.shard_of(home, slot);
        lock(
            index
                .checked_sub(1)
                .and_then(|i| rest.get(i))
                .unwrap_or(first),
        )
    }

    pub(crate) fn lookup(&self, key: FrameKey, generation: u64) -> Option<Arc<[u8]>> {
        self.shard(key).lookup(key, generation)
    }

    /// Admits a frame. The caller drops `evicted` once it holds no lock a
    /// decoded node's drop could take: its page table's above all.
    pub(crate) fn insert(&self, frame: NewFrame, evicted: &mut Evicted) -> Result<(), Error> {
        let envelope = self.shard_envelope();
        self.shard(frame.key).insert(&envelope, frame, evicted)
    }

    pub(crate) fn mark_clean(&self, key: FrameKey, generation: u64) {
        self.shard(key).mark_clean(key, generation);
    }

    pub(crate) fn remove(&self, key: FrameKey) {
        let released = self.shard(key).remove(key);
        if released > 0 {
            *self.pinned() -= released;
        }
    }

    /// Drops every frame of `home`; decoded nodes go with their own cache.
    /// A fresh open of a home owns no frame an earlier open left behind: one
    /// that crashed or closed with unwritten frames would otherwise hold
    /// them dirty, unevictable, for good.
    pub(crate) fn forget(&self, home: HomeId) {
        let released: u64 = self
            .inner
            .shards
            .iter()
            .map(|shard| lock(shard).forget(home))
            .sum();
        if released > 0 {
            *self.pinned() -= released;
        }
    }

    pub(crate) fn dirty_frames(&self, home: HomeId) -> Vec<(u64, u64, Arc<[u8]>)> {
        let mut frames: Vec<_> = self
            .inner
            .shards
            .iter()
            .flat_map(|shard| lock(shard).dirty_frames(home))
            .collect();
        frames.sort_by_key(|(slot, _, _)| *slot);
        frames
    }

    /// Pins a resident frame; only its first pin is charged against the
    /// pool's pinned budget. `Ok(false)`: the frame is not resident.
    pub(crate) fn pin(&self, key: FrameKey, generation: u64, size: u64) -> Result<bool, Error> {
        let mut pinned = self.pinned();
        let mut shard = self.shard(key);
        let Some(pins) = shard.pins_of(key, generation) else {
            return Ok(false);
        };
        if pins == 0 {
            let usage = StorageUsage {
                pinned: *pinned,
                ..StorageUsage::default()
            };
            self.inner
                .envelope
                .admit(&usage, StorageRequest::Pin(size))?;
        }
        if shard.pin(key, generation) == Some(true) {
            *pinned += size;
        }
        Ok(true)
    }

    pub(crate) fn unpin(&self, key: FrameKey, generation: u64) {
        let released = self.shard(key).unpin(key, generation);
        if released > 0 {
            *self.pinned() -= released;
        }
    }
}

pub(super) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn shard_index(home: HomeId, slot: u64, count: usize) -> usize {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in home.to_bytes().into_iter().chain(slot.to_le_bytes()) {
        hash = (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3);
    }
    // A residue modulo the shard count always fits `usize`.
    usize::try_from(hash % usize_to_u64(count)).unwrap_or(0)
}
