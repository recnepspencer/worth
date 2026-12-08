mod admission;
mod lifecycle;

use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::Ordering::Relaxed;
use std::sync::Arc;

use worth_store_physical_format::{ExtentAllocationGeneration, ExtentArenaRange};

use super::budget::CacheBudget;
use super::clock::{ClockPosition, ClockTier, EvictionClock, FrameId};
use super::generation_guard::{generation_precedes, ranges_overlap};
use super::key::{guard_generation, guard_range_from_extent};
use super::pin::PinnedFrameGuard;
use super::slab::{FrameBytes, PageSlabPool};
use super::stats::CacheCounters;
use super::{FrameAddress, FrameCacheDenial, FrameKey, ShardAccess};

pub(super) struct CacheShard {
    budget: Arc<CacheBudget>,
    pinned_bytes: usize,
    reserved_bytes: usize,
    visible: BTreeMap<(FrameAddress, u32), FrameId>,
    entries: HashMap<FrameId, CacheEntry>,
    next_id: FrameId,
    clock: EvictionClock,
    slabs: PageSlabPool,
    closed: bool,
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
    #[cfg(test)]
    pub(super) fn into_guard(self) -> Option<PinnedFrameGuard<'a>> {
        match self {
            Self::Hit(guard) => Some(guard),
            Self::Loading | Self::Miss => None,
        }
    }
}

impl CacheShard {
    pub(super) fn close(&mut self) {
        self.closed = true;
        self.detach_matching(|_| true);
        self.budget.release(self.slabs.discard_idle());
    }

    pub(super) fn complete_key(&self, address: FrameAddress) -> Option<FrameKey> {
        self.visible
            .range((address, 0)..=(address, u32::MAX))
            .find_map(|(_, id)| {
                let key = self.entry_key(*id);
                key.is_complete_artifact().then_some(key)
            })
    }

    pub(super) fn new(budget: Arc<CacheBudget>, clock_capacity: usize) -> Self {
        Self {
            budget,
            pinned_bytes: 0,
            reserved_bytes: 0,
            visible: BTreeMap::new(),
            entries: HashMap::new(),
            next_id: 0,
            clock: EvictionClock::new(clock_capacity),
            slabs: PageSlabPool::default(),
            closed: false,
        }
    }

    pub(super) fn pin<'a>(
        &mut self,
        key: FrameKey,
        shard: ShardAccess<'a>,
        count_miss: bool,
    ) -> Result<PinDecision<'a>, FrameCacheDenial> {
        if self.closed {
            return Err(FrameCacheDenial::Closed);
        }
        let current = self.check_generation(key);
        let resident = match current {
            Ok(()) => self.visible.get(&key.index_key()).copied(),
            Err(denial) => {
                if count_miss {
                    shard.counters.misses.fetch_add(1, Relaxed);
                }
                return Err(denial);
            }
        };
        let Some(id) = resident else {
            if count_miss {
                shard.counters.misses.fetch_add(1, Relaxed);
            }
            return Ok(PinDecision::Miss);
        };
        let CacheEntry::Resident(frame) = self.entries.get_mut(&id).expect("visible frame exists")
        else {
            if count_miss {
                shard.counters.misses.fetch_add(1, Relaxed);
            }
            return Ok(PinDecision::Loading);
        };

        assert!(
            frame.key.matches(key),
            "visible frame identity must match its key"
        );
        let first_pin = frame.pin_count == 0;
        self.budget.pins.acquire(first_pin)?;
        if first_pin {
            let position = frame.position.take().expect("unpinned frame on clock");
            self.clock.remove(position);
            self.pinned_bytes += key.byte_len();
            shard.counters.pinned_frames.fetch_add(1, Relaxed);
        }
        frame.pin_count += 1;
        shard.counters.pin_leases.fetch_add(1, Relaxed);
        frame.referenced = true;
        shard.counters.hits.fetch_add(1, Relaxed);
        Ok(PinDecision::Hit(PinnedFrameGuard::new(
            shard,
            id,
            Arc::clone(&frame.bytes),
        )))
    }

    pub(super) fn evict_clean(&mut self, key: FrameKey) {
        if self
            .visible
            .get(&key.index_key())
            .is_some_and(|id| matches!(self.entries[id], CacheEntry::Resident(_)))
        {
            self.detach_key(key);
        }
    }

    fn detach_key(&mut self, key: FrameKey) {
        let index_key = key.index_key();
        if let Some(&id) = self.visible.get(&index_key)
            && self.entry_key(id).generation() == key.generation()
        {
            self.visible.remove(&index_key);
            self.release_detached(id);
        }
    }

    pub(super) fn invalidate_overlapping(&mut self, range: ExtentArenaRange) {
        let target = guard_range_from_extent(range);
        self.detach_matching(|key| {
            key.extent_range()
                .is_some_and(|frame| ranges_overlap(guard_range_from_extent(frame), target))
        });
    }

    pub(super) fn invalidate_below_floor(&mut self, floor: ExtentAllocationGeneration) {
        let floor = guard_generation(floor);
        self.detach_matching(|key| {
            key.extent_range().is_some()
                && generation_precedes(guard_generation(key.generation()), floor)
        });
    }

    fn detach_matching(&mut self, matches: impl Fn(FrameKey) -> bool) {
        let stale: Vec<_> = self
            .visible
            .iter()
            .filter_map(|(&index_key, &id)| matches(self.entry_key(id)).then_some((index_key, id)))
            .collect();
        for (index_key, id) in stale {
            self.visible.remove(&index_key);
            self.release_detached(id);
        }
    }

    pub(super) fn unpin(&mut self, id: FrameId, counters: &CacheCounters) {
        let frame = self.resident_mut(id);
        frame.pin_count -= 1;
        counters.pin_leases.fetch_sub(1, Relaxed);
        let last_pin = frame.pin_count == 0;
        let key = frame.key;
        let tier = frame.tier;
        self.budget.pins.release(u32::from(last_pin), 1);
        if !last_pin {
            return;
        }

        self.pinned_bytes -= key.byte_len();
        counters.pinned_frames.fetch_sub(1, Relaxed);
        if self.is_visible(key, id) {
            let position = self.clock.push(id, tier, key.byte_len());
            self.resident_mut(id).position = Some(position);
        } else {
            self.remove_resident(id);
        }
    }

    #[cfg(test)]
    pub(super) const fn slab_reuses(&self) -> u64 {
        self.slabs.reuses
    }

    fn check_generation(&self, key: FrameKey) -> Result<(), FrameCacheDenial> {
        if key.extent_range().is_some() {
            return Ok(());
        }
        let current = ExtentAllocationGeneration::OPENED;
        if key.matches_generation(current) {
            Ok(())
        } else {
            Err(FrameCacheDenial::GenerationMismatch {
                current,
                requested: key.generation(),
            })
        }
    }

    fn evict_one(&mut self, counters: &CacheCounters) -> bool {
        while let Some(id) = self.clock.next_candidate() {
            counters
                .eviction_candidate_inspections
                .fetch_add(1, Relaxed);
            let next_tier = self.clock.promotion_tier();
            let frame = self.resident_mut(id);
            frame.position = None;
            if !frame.referenced {
                let key = frame.key.index_key();
                self.visible.remove(&key);
                self.remove_resident(id);
                counters.evictions.fetch_add(1, Relaxed);
                return true;
            }
            let len = frame.key.byte_len();
            frame.referenced = false;
            frame.tier = next_tier;
            let position = self.clock.push(id, next_tier, len);
            self.resident_mut(id).position = Some(position);
        }
        false
    }

    fn release_detached(&mut self, id: FrameId) {
        let CacheEntry::Resident(frame) = &self.entries[&id] else {
            return;
        };
        if frame.pin_count == 0 {
            let position = frame.position.expect("unpinned frame on clock");
            self.clock.remove(position);
            self.remove_resident(id);
        }
    }

    fn remove_resident(&mut self, id: FrameId) {
        let Some(CacheEntry::Resident(frame)) = self.entries.remove(&id) else {
            unreachable!("only a resident frame can be freed");
        };
        let bytes = frame.key.byte_len();
        self.budget.resident.fetch_sub(bytes, Relaxed);
        let released = if self.closed {
            bytes
        } else {
            self.slabs.recycle(frame.bytes)
        };
        self.budget.release(released);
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
