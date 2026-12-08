use std::sync::atomic::Ordering::Relaxed;
use std::sync::{Arc, RwLock};

use super::super::{ledger::ExtentGenerationLedger, pin::FrameLoad, FrameCacheDenial};
use super::{
    CacheCounters, CacheEntry, CacheShard, ClockTier, FrameBytes, FrameId, FrameKey, ResidentFrame,
    ShardAccess,
};

impl CacheShard {
    pub(in crate::physical_runtime::cache) fn reserve_load<'a>(
        &mut self,
        key: FrameKey,
        ledger: &'a RwLock<ExtentGenerationLedger>,
        shard: ShardAccess<'a>,
    ) -> Result<Option<FrameLoad<'a>>, FrameCacheDenial> {
        self.budget.pins.acquire(true)?;
        let Some(bytes) = self.reserve_backing(key.byte_len(), true, shard.counters) else {
            self.budget.pins.release(1, 1);
            return Ok(None);
        };
        let id = self.next_id();
        self.reserved_bytes += key.byte_len();
        self.entries.insert(id, CacheEntry::Loading(key));
        self.visible.insert(key.index_key(), id);
        Ok(Some(FrameLoad::new(ledger, shard, id, key, bytes)))
    }

    pub(in crate::physical_runtime::cache) fn finish_load(
        &mut self,
        id: FrameId,
        key: FrameKey,
        counters: &CacheCounters,
        bytes: &mut Option<Arc<FrameBytes>>,
        ledger: Option<&ExtentGenerationLedger>,
    ) -> Result<(), FrameCacheDenial> {
        if self.closed {
            return Err(FrameCacheDenial::Closed);
        }
        if let Some(ledger) = ledger {
            ledger.check_key(key)?;
        }
        if !self.is_visible(key, id) {
            return Err(FrameCacheDenial::InvalidatedDuringLoad);
        }

        self.reserved_bytes -= key.byte_len();
        self.install(
            id,
            key,
            bytes.take().expect("finished load has bytes"),
            1,
            counters,
        );
        Ok(())
    }

    pub(in crate::physical_runtime::cache) fn cancel_load(
        &mut self,
        id: FrameId,
        bytes: Option<Arc<FrameBytes>>,
    ) {
        let Some(CacheEntry::Loading(key)) = self.entries.remove(&id) else {
            unreachable!("only a reserved load can be cancelled");
        };
        if self.is_visible(key, id) {
            self.visible.remove(&key.index_key());
        }
        let length = key.byte_len();
        self.reserved_bytes -= length;
        let released = match bytes {
            Some(bytes) if !self.closed => self.slabs.recycle(bytes),
            _ => length,
        };
        self.budget.release(released);
        self.budget.pins.release(1, 1);
    }

    pub(in crate::physical_runtime::cache) fn publish_written(
        &mut self,
        key: FrameKey,
        bytes: &Arc<FrameBytes>,
        counters: &CacheCounters,
    ) -> bool {
        if self.closed {
            return true;
        }
        self.detach_key(key);
        if self
            .reserve_backing(key.byte_len(), false, counters)
            .is_none()
        {
            return false;
        }
        let id = self.next_id();
        self.visible.insert(key.index_key(), id);
        self.install(id, key, Arc::clone(bytes), 0, counters);
        true
    }

    pub(in crate::physical_runtime::cache) fn reclaim(
        &mut self,
        bytes: usize,
        counters: &CacheCounters,
    ) {
        while !self.budget.has_room(bytes) {
            self.budget.release(self.slabs.discard_idle());
            if self.budget.has_room(bytes) || !self.evict_one(counters) {
                break;
            }
        }
    }

    pub(in crate::physical_runtime::cache) const fn in_use_bytes(&self) -> (usize, usize) {
        (self.pinned_bytes, self.reserved_bytes)
    }

    fn reserve_backing(
        &mut self,
        bytes: usize,
        reuse: bool,
        counters: &CacheCounters,
    ) -> Option<Option<Arc<FrameBytes>>> {
        loop {
            if reuse && let Some(slab) = self.slabs.take(bytes) {
                return Some(Some(slab));
            }
            if self.budget.reserve(bytes) {
                return Some(None);
            }
            self.budget.release(self.slabs.discard_idle());
            if self.budget.reserve(bytes) {
                return Some(None);
            }
            if !self.evict_one(counters) {
                return None;
            }
        }
    }

    fn next_id(&mut self) -> FrameId {
        let id = self.next_id;
        self.next_id = id.checked_add(1).expect("cache frame sequence exhausted");
        id
    }

    fn install(
        &mut self,
        id: FrameId,
        key: FrameKey,
        bytes: Arc<FrameBytes>,
        pins: usize,
        counters: &CacheCounters,
    ) {
        let len = key.byte_len();
        self.budget.admit_resident(len);
        let tier = ClockTier::Probation;
        let position = if pins == 0 {
            Some(self.clock.push(id, tier, len))
        } else {
            self.pinned_bytes += len;
            counters.pinned_frames.fetch_add(1, Relaxed);
            counters.pin_leases.fetch_add(1, Relaxed);
            None
        };
        self.entries.insert(
            id,
            CacheEntry::Resident(ResidentFrame {
                key,
                bytes,
                pin_count: pins,
                referenced: false,
                tier,
                position,
            }),
        );
    }
}
