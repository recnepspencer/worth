//! A byte-bounded cache for one physical store incarnation.
//!
//! The allocator supplies canonical addresses and publishes a generation advance
//! before reusing an address. Eviction only discards derived bytes. Its generation
//! fence survives for the lifetime of this incarnation.

mod clock;
mod denial;
mod generation_guard;
mod key;
mod ledger;
mod pin;
mod shard;
mod slab;
mod stats;

#[cfg(test)]
mod tests;

use std::io;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::{Mutex, MutexGuard, RwLock, RwLockReadGuard, RwLockWriteGuard};
use worth_store_physical_format::{
    ExtentAllocationGeneration, ExtentArenaRange, RecordArtifactFile,
};

pub(super) use denial::FrameCacheDenial;
pub(super) use key::{FrameAddress, FrameKey};
pub(super) use pin::PinnedFrameGuard;
pub(super) use slab::FrameBytes;
pub use stats::FrameCacheStats;

use ledger::ExtentGenerationLedger;
use shard::CacheShard;
use stats::CacheCounters;

use super::executor::IoPermit;

const SHARD_COUNT: usize = 16;

/// Lock order: `extent_ledger` -> `shards[0]` -> ... -> `shards[SHARD_COUNT - 1]`.
/// Guards (`PinnedFrameGuard::drop`, `FrameLoad::drop`) touch only their own shard.
pub(super) struct PhysicalFrameCache {
    extent_ledger: RwLock<ExtentGenerationLedger>,
    shards: [Mutex<CacheShard>; SHARD_COUNT],
    counters: [CacheCounters; SHARD_COUNT],
    capacity_bytes: usize,
}

impl PhysicalFrameCache {
    pub(super) fn new(capacity_bytes: usize) -> Self {
        Self {
            extent_ledger: RwLock::new(ExtentGenerationLedger::default()),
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
    #[cfg(test)]
    pub(super) fn pin(
        &self,
        key: FrameKey,
        _permit: &IoPermit,
    ) -> Result<Option<PinnedFrameGuard<'_>>, FrameCacheDenial> {
        let shard = self.shard(key.address());
        let ledger = key.extent_range().map(|_| self.read_ledger());
        if let Some(ledger) = ledger.as_ref()
            && let Err(denial) = ledger.check_key(key)
        {
            shard.counters.misses.fetch_add(1, Relaxed);
            return Err(denial);
        }
        Ok(shard.lock().pin(key, shard)?.into_guard())
    }

    /// Reserves shard bytes before invoking the loader outside all locks.
    /// The loader fills the entire destination for the requested key or reports
    /// an error. A concurrent load of the same key is a retryable refusal.
    pub(super) fn pin_or_load(
        &self,
        key: FrameKey,
        permit: impl std::borrow::Borrow<IoPermit>,
        load: impl FnOnce(&mut [u8]) -> io::Result<()>,
    ) -> Result<PinnedFrameGuard<'_>, FrameCacheDenial> {
        let shard = self.shard(key.address());
        let reservation = {
            let ledger = key.extent_range().map(|_| self.read_ledger());
            if let Some(ledger) = ledger.as_ref()
                && let Err(denial) = ledger.check_key(key)
            {
                shard.counters.misses.fetch_add(1, Relaxed);
                return Err(denial);
            }
            let mut state = shard.lock();
            match state.pin(key, shard)? {
                shard::PinDecision::Hit(guard) => return Ok(guard),
                shard::PinDecision::Loading => return Err(FrameCacheDenial::LoadInProgress),
                shard::PinDecision::Miss => state.reserve_load(key, &self.extent_ledger, shard)?,
            }
        };
        // The media loader obtains the permit for its own canonical dispatch.
        drop(permit);
        reservation.fill(load)
    }

    pub(super) fn current_key(
        &self,
        coordinate: worth_store_physical_format::RecordFrameCoordinate,
    ) -> FrameKey {
        let opened = FrameKey::new(coordinate, ExtentAllocationGeneration::OPENED);
        opened.extent_range().map_or(opened, |range| {
            FrameKey::new(coordinate, self.read_ledger().generation(range))
        })
    }

    pub(super) fn require_current(&self, key: FrameKey) -> Result<(), FrameCacheDenial> {
        if key.extent_range().is_some() {
            self.read_ledger().check_key(key)?;
        }
        Ok(())
    }

    /// An immutable artifact's observed complete length travels with its
    /// cached frame. A bounded hit needs neither metadata nor payload I/O.
    pub(super) fn pin_complete_artifact(
        &self,
        artifact: RecordArtifactFile,
        limit: u32,
        _permit: &IoPermit,
    ) -> Option<(
        worth_store_physical_format::RecordFrameCoordinate,
        PinnedFrameGuard<'_>,
    )> {
        let address = FrameAddress::at(artifact, 0);
        let shard = self.shard(address);
        let mut state = shard.lock();
        let key = state.complete_key(address)?;
        if key.coordinate().length() > limit {
            return None;
        }
        match state.pin(key, shard).ok()? {
            shard::PinDecision::Hit(guard) => Some((key.coordinate(), guard)),
            shard::PinDecision::Miss | shard::PinDecision::Loading => None,
        }
    }

    /// Discards a resident clean image. Loads and already-issued pins keep their bytes.
    pub(super) fn evict_clean(&self, key: FrameKey) {
        let shard = self.shard(key.address());
        shard.lock().evict_clean(key, shard.counters);
    }

    /// Advances an extent arena byte range after the owning allocator's reuse
    /// barrier, detaching all overlapping cached frames across every shard.
    pub(super) fn invalidate_extent_range(
        &self,
        range: ExtentArenaRange,
        new_generation: ExtentAllocationGeneration,
    ) -> Result<(), FrameCacheDenial> {
        let mut ledger = self.write_ledger();
        if ledger.admit_range(range, new_generation)? {
            self.detach_extent_range(range);
        }
        Ok(())
    }

    /// A reopened cancellation may have been covered before the seeded floor.
    /// Keep the per-range epochs in that case and discard any overlapping image.
    pub(super) fn invalidate_recovered_extent_range(
        &self,
        range: ExtentArenaRange,
        covered_at: ExtentAllocationGeneration,
    ) -> Result<(), FrameCacheDenial> {
        let mut ledger = self.write_ledger();
        if ledger.generation(range) < covered_at {
            ledger.admit_range(range, covered_at)?;
        }
        self.detach_extent_range(range);
        Ok(())
    }

    fn detach_extent_range(&self, range: ExtentArenaRange) {
        for (state, counters) in self.shards.iter().zip(&self.counters) {
            state
                .lock()
                .expect("physical frame cache shard poisoned")
                .invalidate_overlapping(range, counters);
        }
    }

    /// Seeds a durable reopen generation floor so extent lookups never rewind
    /// below `floor`, detaching any resident extent frames below it.
    pub(super) fn seed_generation_floor(&self, floor: ExtentAllocationGeneration) {
        let mut ledger = self.write_ledger();
        if ledger.seed_floor(floor) {
            for (state, counters) in self.shards.iter().zip(&self.counters) {
                state
                    .lock()
                    .expect("physical frame cache shard poisoned")
                    .invalidate_below_floor(floor, counters);
            }
        }
    }

    pub(super) fn stats(&self) -> FrameCacheStats {
        FrameCacheStats::snapshot(self.capacity_bytes, &self.counters)
    }

    /// Detaches cached images and prevents new admissions. Images already
    /// shared with an operation remain readable under its own allocation.
    pub(super) fn close(&self) {
        let _ledger = self.write_ledger();
        for (state, counters) in self.shards.iter().zip(&self.counters) {
            state
                .lock()
                .expect("physical frame cache shard poisoned")
                .close(counters);
        }
    }

    fn read_ledger(&self) -> RwLockReadGuard<'_, ExtentGenerationLedger> {
        self.extent_ledger
            .read()
            .expect("extent generation ledger poisoned")
    }

    fn write_ledger(&self) -> RwLockWriteGuard<'_, ExtentGenerationLedger> {
        self.extent_ledger
            .write()
            .expect("extent generation ledger poisoned")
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
