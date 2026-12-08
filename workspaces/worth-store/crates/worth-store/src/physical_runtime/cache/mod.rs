//! A byte-bounded cache for one physical store incarnation.
//!
//! The allocator supplies canonical addresses and publishes a generation advance
//! before reusing an address. Eviction only discards derived bytes. Its generation
//! fence survives for the lifetime of this incarnation.

mod admission;
mod budget;
mod clock;
mod denial;
mod generation_guard;
mod key;
mod ledger;
mod pin;
mod pin_budget;
mod shard;
mod slab;
pub(crate) mod staging;
mod stats;

#[cfg(test)]
mod tests;

#[cfg(test)]
use std::sync::atomic::Ordering::Relaxed;
use std::sync::{Arc, Mutex, MutexGuard, RwLock, RwLockReadGuard, RwLockWriteGuard};
use worth_store_physical_format::{
    ExtentAllocationGeneration, ExtentArenaRange, RecordArtifactFile,
};

pub(super) use denial::FrameCacheDenial;
pub(super) use key::{FrameAddress, FrameKey};
pub(super) use pin::{OwnedFramePin, PinnedFrameGuard, UncachedFramePin};
pub(super) use slab::FrameBytes;
pub(super) use stats::FrameCacheActivity;
pub use stats::FrameCacheStats;

use budget::CacheBudget;
use ledger::ExtentGenerationLedger;
use shard::CacheShard;
use stats::CacheCounters;

#[cfg(test)]
use super::executor::IoPermit;

const SHARD_COUNT: usize = 16;

/// Extent operations acquire the ledger before any shard. Each operation
/// holds at most one shard at a time.
/// Guards (`PinnedFrameGuard::drop`, `FrameLoad::drop`) touch only their own shard.
pub(super) struct PhysicalFrameCache {
    extent_ledger: RwLock<ExtentGenerationLedger>,
    shards: [Mutex<CacheShard>; SHARD_COUNT],
    counters: [CacheCounters; SHARD_COUNT],
    budget: Arc<CacheBudget>,
    #[cfg(feature = "certification-test-authority")]
    catalog_write: Mutex<()>,
}

impl std::fmt::Debug for PhysicalFrameCache {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("PhysicalFrameCache")
            .field("stats", &self.stats())
            .finish()
    }
}

impl PhysicalFrameCache {
    #[cfg(test)]
    pub(super) fn new(capacity_bytes: usize) -> Self {
        Self::with_pin_limits(capacity_bytes, u32::MAX, u32::MAX)
    }

    pub(super) fn with_pin_limits(
        capacity_bytes: usize,
        pinned_frames: u32,
        pin_leases: u32,
    ) -> Self {
        let budget = Arc::new(CacheBudget::new(capacity_bytes, pinned_frames, pin_leases));
        Self {
            extent_ledger: RwLock::new(ExtentGenerationLedger::default()),
            shards: std::array::from_fn(|_| {
                // This controls CLOCK promotion only. All shards draw from the same byte budget.
                Mutex::new(CacheShard::new(Arc::clone(&budget), capacity_bytes))
            }),
            counters: std::array::from_fn(|_| CacheCounters::default()),
            budget,
            #[cfg(feature = "certification-test-authority")]
            catalog_write: Mutex::new(()),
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
        Ok(shard.lock().pin(key, shard, true)?.into_guard())
    }

    /// Reserves cache bytes before invoking the loader outside all locks.
    /// The loader fills the entire destination for the requested key or reports
    /// an error. A concurrent load of the same key is a retryable refusal.
    #[cfg(test)]
    pub(super) fn pin_or_load(
        &self,
        key: FrameKey,
        permit: impl std::borrow::Borrow<IoPermit>,
        load: impl FnOnce(&mut [u8]) -> std::io::Result<()>,
    ) -> Result<PinnedFrameGuard<'_>, FrameCacheDenial> {
        self.load_admitted(key, || drop(permit), load)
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
    ) -> Result<
        Option<(
            worth_store_physical_format::RecordFrameCoordinate,
            PinnedFrameGuard<'_>,
        )>,
        FrameCacheDenial,
    > {
        let address = FrameAddress::at(artifact, 0);
        let shard = self.shard(address);
        let mut state = shard.lock();
        let Some(key) = state
            .complete_key(address)
            .filter(|key| key.coordinate().length() <= limit)
        else {
            return Ok(None);
        };
        match state.pin(key, shard, true)? {
            shard::PinDecision::Hit(guard) => Ok(Some((key.coordinate(), guard))),
            shard::PinDecision::Miss | shard::PinDecision::Loading => Ok(None),
        }
    }

    /// Detaches an exact image or load. Already-issued pins keep their bytes.
    pub(super) fn evict_clean(&self, key: FrameKey) {
        let shard = self.shard(key.address());
        shard.lock().evict_clean(key);
    }

    /// Advances an extent arena byte range after the owning allocator's reuse
    /// barrier, detaching all overlapping cached frames across every shard.
    #[cfg(test)]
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
    #[cfg(test)]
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

    #[cfg(any(test, feature = "certification-test-authority"))]
    /// Detaches every cached range overlapping an in-place replacement, including loads.
    pub(super) fn invalidate_replacement(
        &self,
        coordinate: worth_store_physical_format::RecordFrameCoordinate,
    ) {
        for shard in &self.shards {
            shard
                .lock()
                .expect("physical frame cache shard poisoned")
                .invalidate_replacement(coordinate);
        }
    }

    #[cfg(feature = "certification-test-authority")]
    pub(super) fn catalog_write(&self) -> MutexGuard<'_, ()> {
        self.catalog_write
            .lock()
            .expect("catalog mutation lock poisoned")
    }

    #[cfg(feature = "certification-test-authority")]
    pub(super) fn invalidate_catalog(&self) {
        for shard in &self.shards {
            shard
                .lock()
                .expect("physical frame cache shard poisoned")
                .invalidate_catalog();
        }
    }

    fn detach_extent_range(&self, range: ExtentArenaRange) {
        for state in &self.shards {
            state
                .lock()
                .expect("physical frame cache shard poisoned")
                .invalidate_overlapping(range);
        }
    }

    /// Seeds a durable reopen generation floor so extent lookups never rewind
    /// below `floor`, detaching any resident extent frames below it.
    pub(super) fn seed_generation_floor(&self, floor: ExtentAllocationGeneration) {
        let mut ledger = self.write_ledger();
        if ledger.seed_floor(floor) {
            for state in &self.shards {
                state
                    .lock()
                    .expect("physical frame cache shard poisoned")
                    .invalidate_below_floor(floor);
            }
        }
    }

    /// Serving must establish integrity under its own runtime authority.
    pub(super) fn invalidate_integrity_validation_for_runtime_transition(&self) {
        for shard in &self.shards {
            shard
                .lock()
                .expect("physical frame cache shard poisoned")
                .clear_integrity_validation();
        }
    }

    #[cfg(feature = "certification-test-authority")]
    pub(super) fn drain_unpinned_clean_frames(&self) -> u64 {
        self.shards
            .iter()
            .map(|shard| {
                shard
                    .lock()
                    .expect("physical frame cache shard poisoned")
                    .drain_unpinned()
            })
            .sum()
    }

    pub(super) fn stats(&self) -> FrameCacheStats {
        FrameCacheStats::snapshot(&self.budget, &self.counters)
    }

    /// Detaches cached images and prevents new admissions. Images already
    /// shared with an operation remain readable under its own allocation.
    pub(super) fn close(&self) {
        let _ledger = self.write_ledger();
        for state in &self.shards {
            state
                .lock()
                .expect("physical frame cache shard poisoned")
                .close();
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
        self.shard_at(address.shard_index())
    }

    fn shard_at(&self, index: usize) -> ShardAccess<'_> {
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
