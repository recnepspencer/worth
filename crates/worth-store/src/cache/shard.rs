//! One shard of the frame cache: a two-tier CLOCK ring of frames.
//!
//! New frames enter the probation tier. A hit sets the frame's reference
//! bit; the verified hand (`kernel::clock_probe`) promotes referenced frames
//! to the protected tier and demotes protected frames that went cold, so a
//! scan of once-read pages cannot flush the working set. Dirty frames and
//! frames pinned by a [`crate::PinnedFrame`] are never victims; when every
//! frame is one of those, the probe fails closed after at most `2 * len`
//! probes instead of spinning.

use std::collections::BTreeMap;
use std::sync::Arc;

use worth_id::HomeId;

use crate::kernel::{clock_probe, frame_lookup_matches, ClockEntry, GuardIdentity, GuardRange};
use crate::{Error, StorageBudgetEnvelope, StorageRequest, StorageUsage};

/// A page slot of one home.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) struct FrameKey {
    pub(crate) home: HomeId,
    pub(crate) slot: u64,
}

struct Frame {
    key: FrameKey,
    generation: u64,
    bytes: Arc<[u8]>,
    dirty: bool,
    pins: u32,
}

impl Frame {
    fn identity(&self) -> GuardIdentity {
        identity(self.key.slot, self.generation)
    }

    fn held(&self) -> bool {
        self.dirty || self.pins > 0
    }
}

/// The identity a frame is filled and looked up under: one page slot at one
/// generation.
pub(crate) fn identity(slot: u64, generation: u64) -> GuardIdentity {
    GuardIdentity {
        range: GuardRange {
            arena: 0,
            offset: slot,
            length: 1,
        },
        generation,
    }
}

#[derive(Default)]
pub(crate) struct ShardCounters {
    pub(crate) hits: u64,
    pub(crate) misses: u64,
    pub(crate) evictions: u64,
    pub(crate) saturations: u64,
    pub(crate) max_probes: usize,
    pub(crate) last_probes: usize,
}

pub(crate) struct Shard {
    id: usize,
    frames: Vec<Frame>,
    clock: Vec<ClockEntry>,
    index: BTreeMap<FrameKey, usize>,
    hand: usize,
    pub(crate) resident: u64,
    pub(crate) pinned: u64,
    pub(crate) dirty: u64,
    pub(crate) counters: ShardCounters,
}

impl Shard {
    pub(crate) fn new(id: usize) -> Self {
        Self {
            id,
            frames: Vec::new(),
            clock: Vec::new(),
            index: BTreeMap::new(),
            hand: 0,
            resident: 0,
            pinned: 0,
            dirty: 0,
            counters: ShardCounters::default(),
        }
    }

    pub(crate) fn len(&self) -> usize {
        self.frames.len()
    }

    /// The frame's bytes, only at the exact generation requested; a frame of
    /// an older generation of the slot is dropped.
    pub(crate) fn lookup(&mut self, key: FrameKey, generation: u64) -> Option<Arc<[u8]>> {
        let Some(&at) = self.index.get(&key) else {
            self.counters.misses += 1;
            return None;
        };
        if !frame_lookup_matches(self.frames[at].identity(), identity(key.slot, generation)) {
            self.counters.misses += 1;
            if !self.frames[at].held() {
                self.evict(at);
            }
            return None;
        }
        self.counters.hits += 1;
        self.clock[at].referenced = true;
        Some(self.frames[at].bytes.clone())
    }

    /// Admits a frame, evicting cold frames until it fits the shard budget.
    pub(crate) fn insert(
        &mut self,
        envelope: &StorageBudgetEnvelope,
        key: FrameKey,
        generation: u64,
        bytes: Arc<[u8]>,
        dirty: bool,
    ) -> Result<(), Error> {
        if let Some(&at) = self.index.get(&key) {
            self.discard(at)?;
        }
        let size = bytes.len() as u64;
        let mut probes = 0;
        while !envelope.admits(&self.usage(), StorageRequest::Resident(size)) {
            if self.frames.is_empty() {
                return envelope.admit(&self.usage(), StorageRequest::Resident(size));
            }
            let probe = clock_probe(&mut self.clock, self.hand);
            probes += probe.probes;
            self.record_probes(probes);
            match probe.victim {
                Some(victim) => {
                    self.evict(victim);
                    self.counters.evictions += 1;
                }
                None => {
                    self.counters.saturations += 1;
                    return Err(Error::CacheSaturated {
                        shard: self.id,
                        probes: probe.probes,
                    });
                }
            }
        }
        self.index.insert(key, self.frames.len());
        self.clock.push(ClockEntry {
            pinned: dirty,
            referenced: false,
            protected: false,
        });
        self.frames.push(Frame {
            key,
            generation,
            bytes,
            dirty,
            pins: 0,
        });
        self.resident += size;
        if dirty {
            self.dirty += size;
        }
        Ok(())
    }

    fn record_probes(&mut self, probes: usize) {
        self.counters.last_probes = probes;
        self.counters.max_probes = self.counters.max_probes.max(probes);
    }

    fn usage(&self) -> StorageUsage {
        StorageUsage {
            resident: self.resident,
            pinned: self.pinned,
            dirty: self.dirty,
            wal_tail: 0,
        }
    }

    /// Removes a frame that a newer write of the same slot replaces.
    fn discard(&mut self, at: usize) -> Result<(), Error> {
        if self.frames[at].pins > 0 {
            return Err(Error::PinRefused {
                reason: "a pinned frame cannot be replaced",
            });
        }
        self.evict(at);
        Ok(())
    }

    fn evict(&mut self, at: usize) {
        let frame = self.frames.swap_remove(at);
        self.clock.swap_remove(at);
        self.index.remove(&frame.key);
        if let Some(moved) = self.frames.get(at) {
            self.index.insert(moved.key, at);
        }
        self.resident -= frame.bytes.len() as u64;
        if frame.dirty {
            self.dirty -= frame.bytes.len() as u64;
        }
        self.pinned -= u64::from(frame.pins.min(1)) * frame.bytes.len() as u64;
        self.hand = if self.frames.is_empty() {
            0
        } else {
            at % self.frames.len()
        };
    }

    /// Forgets a frame outright (its page was retired); returns the pinned
    /// bytes that leave with it.
    pub(crate) fn remove(&mut self, key: FrameKey) -> u64 {
        let Some(&at) = self.index.get(&key) else {
            return 0;
        };
        let frame = &self.frames[at];
        let released = u64::from(frame.pins.min(1)) * frame.bytes.len() as u64;
        self.evict(at);
        released
    }

    /// Drops every frame of `home`; returns the pinned bytes released.
    pub(crate) fn forget(&mut self, home: HomeId) -> u64 {
        let keys: Vec<FrameKey> = self
            .frames
            .iter()
            .filter(|frame| frame.key.home == home)
            .map(|frame| frame.key)
            .collect();
        keys.into_iter().map(|key| self.remove(key)).sum()
    }

    pub(crate) fn mark_clean(&mut self, key: FrameKey, generation: u64) {
        if let Some(&at) = self.index.get(&key)
            && self.frames[at].generation == generation
            && self.frames[at].dirty
        {
            self.frames[at].dirty = false;
            self.dirty -= self.frames[at].bytes.len() as u64;
            self.clock[at].pinned = self.frames[at].held();
        }
    }

    /// How many pins the resident frame at `generation` holds.
    pub(crate) fn pins_of(&self, key: FrameKey, generation: u64) -> Option<u32> {
        let &at = self.index.get(&key)?;
        let frame = &self.frames[at];
        (frame.generation == generation).then_some(frame.pins)
    }

    /// Pins a resident frame at `generation`; `Some(true)` on its first pin.
    pub(crate) fn pin(&mut self, key: FrameKey, generation: u64) -> Option<bool> {
        let &at = self.index.get(&key)?;
        let frame = &mut self.frames[at];
        if frame.generation != generation {
            return None;
        }
        frame.pins += 1;
        self.clock[at].pinned = true;
        if frame.pins == 1 {
            self.pinned += frame.bytes.len() as u64;
        }
        Some(frame.pins == 1)
    }

    /// Releases one pin of the frame at `generation`; returns the size
    /// released when it was the last. A pin whose frame was retired (and
    /// whose slot may now hold a newer generation) releases nothing.
    pub(crate) fn unpin(&mut self, key: FrameKey, generation: u64) -> u64 {
        let Some(&at) = self.index.get(&key) else {
            return 0;
        };
        let frame = &mut self.frames[at];
        if frame.generation != generation || frame.pins == 0 {
            return 0;
        }
        frame.pins -= 1;
        self.clock[at].pinned = frame.held();
        if frame.pins == 0 {
            let size = frame.bytes.len() as u64;
            self.pinned -= size;
            return size;
        }
        0
    }

    /// The bytes of `home`'s dirty frames, by slot.
    pub(crate) fn dirty_frames(&self, home: HomeId) -> Vec<(u64, u64, Arc<[u8]>)> {
        self.frames
            .iter()
            .filter(|frame| frame.dirty && frame.key.home == home)
            .map(|frame| (frame.key.slot, frame.generation, frame.bytes.clone()))
            .collect()
    }
}
