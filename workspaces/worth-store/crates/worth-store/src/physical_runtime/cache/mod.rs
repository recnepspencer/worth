//! A byte-bounded cache for one physical store incarnation.
//!
//! The allocator supplies canonical addresses and publishes a generation advance
//! before reusing an address. Eviction only discards derived bytes. Its generation
//! fence survives for the lifetime of this incarnation.

mod clock;
mod denial;
#[cfg_attr(
    not(test),
    allow(
        dead_code,
        reason = "the verbatim Verus kernel also covers allocator writeback fences"
    )
)]
mod generation_guard;
mod key;
mod pin;
mod shard;
mod slab;
mod stats;

#[cfg(test)]
mod tests;

use std::io;
use std::sync::{Mutex, MutexGuard};
use worth_store_physical_format::ExtentAllocationGeneration;

pub(super) use denial::FrameCacheDenial;
pub(super) use key::{FrameAddress, FrameKey};
pub(super) use pin::PinnedFrameGuard;
pub use stats::FrameCacheStats;

use shard::CacheShard;
use stats::CacheCounters;

use super::executor::IoPermit;

const SHARD_COUNT: usize = 16;

pub(super) struct PhysicalFrameCache {
    shards: [Mutex<CacheShard>; SHARD_COUNT],
    counters: [CacheCounters; SHARD_COUNT],
    capacity_bytes: usize,
}

impl PhysicalFrameCache {
    pub(super) fn new(capacity_bytes: usize) -> Self {
        Self {
            shards: std::array::from_fn(|index| {
                let capacity = capacity_bytes / SHARD_COUNT
                    + usize::from(index < capacity_bytes % SHARD_COUNT);
                Mutex::new(CacheShard::new(capacity))
            }),
            counters: std::array::from_fn(|_| CacheCounters::default()),
            capacity_bytes,
        }
    }

    /// Pins an exact, currently visible frame without performing media I/O.
    pub(super) fn pin(
        &self,
        key: FrameKey,
        _permit: &IoPermit,
    ) -> Result<Option<PinnedFrameGuard<'_>>, FrameCacheDenial> {
        let shard = self.shard(key.address());
        Ok(shard.lock().pin(key, shard)?.into_guard())
    }

    /// Reserves shard bytes before invoking the loader outside the shard lock.
    /// The loader fills the entire destination for the requested key or reports
    /// an error. A concurrent load of the same key is a retryable refusal.
    pub(super) fn pin_or_load(
        &self,
        key: FrameKey,
        _permit: &IoPermit,
        load: impl FnOnce(&mut [u8]) -> io::Result<()>,
    ) -> Result<PinnedFrameGuard<'_>, FrameCacheDenial> {
        let shard = self.shard(key.address());
        let reservation = {
            let mut state = shard.lock();
            match state.pin(key, shard)? {
                shard::PinDecision::Hit(guard) => return Ok(guard),
                shard::PinDecision::Loading => return Err(FrameCacheDenial::LoadInProgress),
                shard::PinDecision::Miss => state.reserve_load(key, shard)?,
            }
        };
        reservation.fill(load)
    }

    /// Invalidates an exact key. Already-issued guards retain their bytes.
    pub(super) fn invalidate(&self, key: FrameKey) -> Result<bool, FrameCacheDenial> {
        let shard = self.shard(key.address());
        shard.lock().invalidate(key, shard.counters)
    }

    /// Advances a canonical address after the owning allocator's reuse barrier.
    /// All lengths at this address share the fence and the shard.
    pub(super) fn invalidate_address_generation(
        &self,
        address: FrameAddress,
        new_generation: ExtentAllocationGeneration,
    ) -> Result<(), FrameCacheDenial> {
        let shard = self.shard(address);
        shard
            .lock()
            .advance(address, new_generation, shard.counters)
    }

    pub(super) fn stats(&self) -> FrameCacheStats {
        FrameCacheStats::snapshot(self.capacity_bytes, &self.counters)
    }

    fn shard(&self, address: FrameAddress) -> ShardAccess<'_> {
        let index = address.shard_index();
        ShardAccess {
            state: &self.shards[index],
            counters: &self.counters[index],
        }
    }
}

#[derive(Clone, Copy)]
struct ShardAccess<'a> {
    state: &'a Mutex<CacheShard>,
    counters: &'a CacheCounters,
}

impl ShardAccess<'_> {
    fn lock(&self) -> MutexGuard<'_, CacheShard> {
        self.state
            .lock()
            .expect("physical frame cache shard poisoned")
    }
}
