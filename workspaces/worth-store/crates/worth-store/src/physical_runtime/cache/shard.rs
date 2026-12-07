use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::Ordering::Relaxed;
use std::sync::{Arc, RwLock};

use worth_store_physical_format::{ExtentAllocationGeneration, ExtentArenaRange};

use super::clock::{ClockPosition, ClockTier, EvictionClock, FrameId};
use super::generation_guard::{generation_precedes, ranges_overlap};
use super::key::{guard_generation, guard_range_from_extent};
use super::ledger::ExtentGenerationLedger;
use super::pin::{FrameLoad, PinnedFrameGuard};
use super::slab::{FrameBytes, PageSlabPool};
use super::stats::CacheCounters;
use super::{FrameAddress, FrameCacheDenial, FrameKey, ShardAccess};

pub(super) struct CacheShard {
    capacity_bytes: usize,
    resident_bytes: usize,
    pinned_bytes: usize,
    reserved_bytes: usize,
    fences: HashMap<FrameAddress, ExtentAllocationGeneration>,
    visible: BTreeMap<(FrameAddress, u32), FrameId>,
    entries: HashMap<FrameId, CacheEntry>,
    next_id: FrameId,
    clock: EvictionClock,
    slabs: PageSlabPool,
}

enum CacheEntry {
    Loading(FrameKey),
    Resident(ResidentFrame),
}

struct ResidentFrame {
    key: FrameKey,
    bytes: Arc<FrameBytes>,
    pin_count: usize,
    referenced: bool,
    tier: ClockTier,
    position: Option<ClockPosition>,
}

pub(super) enum PinDecision<'a> {
    Hit(PinnedFrameGuard<'a>),
    Loading,
    Miss,
}

impl<'a> PinDecision<'a> {
    pub(super) fn into_guard(self) -> Option<PinnedFrameGuard<'a>> {
        match self {
            Self::Hit(guard) => Some(guard),
            Self::Loading | Self::Miss => None,
        }
    }
}

impl CacheShard {
    pub(super) fn new(capacity_bytes: usize) -> Self {
        Self {
            capacity_bytes,
            resident_bytes: 0,
            pinned_bytes: 0,
            reserved_bytes: 0,
            fences: HashMap::new(),
            visible: BTreeMap::new(),
            entries: HashMap::new(),
            next_id: 0,
            clock: EvictionClock::new(capacity_bytes),
            slabs: PageSlabPool::default(),
        }
    }

    pub(super) fn pin<'a>(
        &mut self,
        key: FrameKey,
        shard: ShardAccess<'a>,
    ) -> Result<PinDecision<'a>, FrameCacheDenial> {
        let current = self.check_generation(key);
        let resident = match current {
            Ok(()) => self.visible.get(&key.index_key()).copied(),
            Err(denial) => {
                shard.counters.misses.fetch_add(1, Relaxed);
                return Err(denial);
            }
        };
        let Some(id) = resident else {
            shard.counters.misses.fetch_add(1, Relaxed);
            return Ok(PinDecision::Miss);
        };
        let CacheEntry::Resident(frame) = self.entries.get_mut(&id).expect("visible frame exists")
        else {
            shard.counters.misses.fetch_add(1, Relaxed);
            return Ok(PinDecision::Loading);
        };

        assert!(
            frame.key.matches(key),
            "visible frame identity must match its key"
        );
        if frame.pin_count == 0 {
            let position = frame.position.take().expect("unpinned frame on clock");
            self.clock.remove(position);
            self.pinned_bytes += key.byte_len();
            shard.counters.pinned_frames.fetch_add(1, Relaxed);
        }
        frame.pin_count += 1;
        frame.referenced = true;
        shard.counters.hits.fetch_add(1, Relaxed);
        Ok(PinDecision::Hit(PinnedFrameGuard::new(
            shard,
            id,
            Arc::clone(&frame.bytes),
        )))
    }

    pub(super) fn reserve_load<'a>(
        &mut self,
        key: FrameKey,
        extent_ledger: &'a RwLock<ExtentGenerationLedger>,
        shard: ShardAccess<'a>,
    ) -> Result<FrameLoad<'a>, FrameCacheDenial> {
        let requested_bytes = key.byte_len();
        self.check_capacity(requested_bytes)?;
        let resident_budget = self.capacity_bytes - self.reserved_bytes - requested_bytes;
        while self.resident_bytes > resident_budget {
            self.evict_one(shard.counters);
        }
        let idle_budget = resident_budget - self.resident_bytes;
        let bytes = self.slabs.take(requested_bytes, idle_budget);

        let id = self.next_id;
        self.next_id = id.checked_add(1).expect("cache frame sequence exhausted");
        self.reserved_bytes += requested_bytes;
        self.entries.insert(id, CacheEntry::Loading(key));
        self.visible.insert(key.index_key(), id);
        Ok(FrameLoad::new(extent_ledger, shard, id, key, bytes))
    }

    pub(super) fn finish_load(
        &mut self,
        id: FrameId,
        key: FrameKey,
        counters: &CacheCounters,
        bytes: &mut Option<Arc<FrameBytes>>,
    ) -> Result<(), FrameCacheDenial> {
        self.check_generation(key)?;
        if !self.is_visible(key, id) {
            return Err(FrameCacheDenial::InvalidatedDuringLoad);
        }

        let bytes = bytes.take().expect("finished load has bytes");
        let len = key.byte_len();
        self.reserved_bytes -= len;
        self.resident_bytes += len;
        self.pinned_bytes += len;
        counters
            .resident_bytes
            .store(self.resident_bytes as u64, Relaxed);
        counters.pinned_frames.fetch_add(1, Relaxed);
        self.entries.insert(
            id,
            CacheEntry::Resident(ResidentFrame {
                key,
                bytes,
                pin_count: 1,
                referenced: false,
                tier: ClockTier::Probation,
                position: None,
            }),
        );
        Ok(())
    }

    pub(super) fn cancel_load(&mut self, id: FrameId, bytes: Option<Arc<FrameBytes>>) {
        let Some(CacheEntry::Loading(key)) = self.entries.remove(&id) else {
            unreachable!("only a reserved load can be cancelled");
        };
        if self.is_visible(key, id) {
            self.visible.remove(&key.index_key());
        }
        self.reserved_bytes -= key.byte_len();
        if let Some(bytes) = bytes {
            self.slabs.recycle(bytes);
        }
    }

    pub(super) fn invalidate(
        &mut self,
        key: FrameKey,
        counters: &CacheCounters,
    ) -> Result<bool, FrameCacheDenial> {
        self.check_generation(key)?;
        let Some(id) = self.visible.remove(&key.index_key()) else {
            return Ok(false);
        };
        self.release_detached(id, counters);
        Ok(true)
    }

    pub(super) fn advance(
        &mut self,
        address: FrameAddress,
        new_generation: ExtentAllocationGeneration,
        counters: &CacheCounters,
    ) -> Result<(), FrameCacheDenial> {
        let current = self.generation(address);
        if new_generation == current {
            return Ok(());
        }
        if !generation_precedes(guard_generation(current), guard_generation(new_generation)) {
            return Err(FrameCacheDenial::GenerationMismatch {
                current,
                requested: new_generation,
            });
        }
        self.fences.insert(address, new_generation);
        let variants = (address, 0)..=(address, u32::MAX);
        while let Some((&key, &id)) = self.visible.range(variants.clone()).next() {
            self.visible.remove(&key);
            self.release_detached(id, counters);
        }
        Ok(())
    }

    pub(super) fn invalidate_overlapping(
        &mut self,
        range: ExtentArenaRange,
        counters: &CacheCounters,
    ) {
        let target = guard_range_from_extent(range);
        self.detach_matching(counters, |key| {
            key.extent_range()
                .is_some_and(|frame| ranges_overlap(guard_range_from_extent(frame), target))
        });
    }

    pub(super) fn invalidate_below_floor(
        &mut self,
        floor: ExtentAllocationGeneration,
        counters: &CacheCounters,
    ) {
        let floor = guard_generation(floor);
        self.detach_matching(counters, |key| {
            key.extent_range().is_some()
                && generation_precedes(guard_generation(key.generation()), floor)
        });
    }

    fn detach_matching(&mut self, counters: &CacheCounters, matches: impl Fn(FrameKey) -> bool) {
        let stale: Vec<_> = self
            .visible
            .iter()
            .filter_map(|(&index_key, &id)| matches(self.entry_key(id)).then_some((index_key, id)))
            .collect();
        for (index_key, id) in stale {
            self.visible.remove(&index_key);
            self.release_detached(id, counters);
        }
    }

    pub(super) fn unpin(&mut self, id: FrameId, counters: &CacheCounters) {
        let frame = self.resident_mut(id);
        frame.pin_count -= 1;
        if frame.pin_count > 0 {
            return;
        }

        let key = frame.key;
        let tier = frame.tier;
        self.pinned_bytes -= key.byte_len();
        counters.pinned_frames.fetch_sub(1, Relaxed);
        if self.is_visible(key, id) {
            let position = self.clock.push(id, tier, key.byte_len());
            self.resident_mut(id).position = Some(position);
        } else {
            self.remove_resident(id, counters);
        }
    }

    #[cfg(test)]
    pub(super) const fn slab_reuses(&self) -> u64 {
        self.slabs.reuses
    }

    fn generation(&self, address: FrameAddress) -> ExtentAllocationGeneration {
        self.fences
            .get(&address)
            .copied()
            .unwrap_or(ExtentAllocationGeneration::OPENED)
    }

    fn check_generation(&self, key: FrameKey) -> Result<(), FrameCacheDenial> {
        if key.extent_range().is_some() {
            return Ok(());
        }
        let current = self.generation(key.address());
        if key.matches_generation(current) {
            Ok(())
        } else {
            Err(FrameCacheDenial::GenerationMismatch {
                current,
                requested: key.generation(),
            })
        }
    }

    fn check_capacity(&self, requested_bytes: usize) -> Result<(), FrameCacheDenial> {
        let capacity_bytes = self.capacity_bytes;
        if requested_bytes > capacity_bytes {
            return Err(FrameCacheDenial::ExceedsShardCapacity {
                capacity_bytes,
                requested_bytes,
            });
        }
        if requested_bytes > capacity_bytes - self.pinned_bytes {
            return Err(FrameCacheDenial::CapacityPinned {
                capacity_bytes,
                pinned_bytes: self.pinned_bytes,
                requested_bytes,
            });
        }
        if requested_bytes > capacity_bytes - self.pinned_bytes - self.reserved_bytes {
            return Err(FrameCacheDenial::CapacityReserved {
                capacity_bytes,
                reserved_bytes: self.reserved_bytes,
                requested_bytes,
            });
        }
        Ok(())
    }

    fn evict_one(&mut self, counters: &CacheCounters) {
        loop {
            let id = self
                .clock
                .next_candidate()
                .expect("reservation has evictable bytes");
            let next_tier = self.clock.promotion_tier();
            let frame = self.resident_mut(id);
            frame.position = None;
            if !frame.referenced {
                let key = frame.key.index_key();
                self.visible.remove(&key);
                self.remove_resident(id, counters);
                counters.evictions.fetch_add(1, Relaxed);
                return;
            }
            let len = frame.key.byte_len();
            frame.referenced = false;
            frame.tier = next_tier;
            let position = self.clock.push(id, next_tier, len);
            self.resident_mut(id).position = Some(position);
        }
    }

    fn release_detached(&mut self, id: FrameId, counters: &CacheCounters) {
        let CacheEntry::Resident(frame) = &self.entries[&id] else {
            return;
        };
        if frame.pin_count == 0 {
            let position = frame.position.expect("unpinned frame on clock");
            self.clock.remove(position);
            self.remove_resident(id, counters);
        }
    }

    fn remove_resident(&mut self, id: FrameId, counters: &CacheCounters) {
        let Some(CacheEntry::Resident(frame)) = self.entries.remove(&id) else {
            unreachable!("only a resident frame can be freed");
        };
        self.resident_bytes -= frame.key.byte_len();
        counters
            .resident_bytes
            .store(self.resident_bytes as u64, Relaxed);
        self.slabs.recycle(frame.bytes);
    }

    fn resident_mut(&mut self, id: FrameId) -> &mut ResidentFrame {
        match self.entries.get_mut(&id) {
            Some(CacheEntry::Resident(frame)) => frame,
            _ => unreachable!("only a resident frame has a pin or clock position"),
        }
    }

    fn entry_key(&self, id: FrameId) -> FrameKey {
        match &self.entries[&id] {
            CacheEntry::Loading(key) => *key,
            CacheEntry::Resident(frame) => frame.key,
        }
    }

    fn is_visible(&self, key: FrameKey, id: FrameId) -> bool {
        self.visible.get(&key.index_key()) == Some(&id)
    }
}
