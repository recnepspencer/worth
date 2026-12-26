//! One shard of the cache: a two-tier CLOCK ring of page frames and
//! decoded nodes, held under one resident ceiling.
//!
//! New entries enter the probation tier. A hit sets the entry's reference
//! bit; the verified hand (`kernel::clock_probe`) promotes referenced
//! entries to the protected tier and demotes protected entries that went
//! cold, so a passing scan of once-read pages takes the cold entries before
//! the working set. After each eviction the hand moves past the freed place,
//! so entries nobody reads again go cold and leave. Dirty frames and frames
//! pinned by a [`crate::PinnedFrame`] are never victims; when every entry is
//! one of those, the probe fails closed after at most `2 * len` probes
//! instead of spinning.

use std::collections::BTreeMap;
use std::sync::Arc;

use worth_id::{usize_to_u64, HomeId};

use crate::cache::decoded::{Asked, Evicted, Released};
use crate::cache::entry::{
    identity, node_key, Entry, EntryKey, Frame, FrameKey, NewFrame, NodeCharge,
};
use crate::kernel::{clock_probe, frame_lookup_matches, ClockEntry};
use crate::{Error, PageRef, StorageBudgetEnvelope, StorageRequest, StorageUsage};

#[derive(Default)]
pub(crate) struct ShardCounters {
    pub(crate) hits: u64,
    pub(crate) misses: u64,
    pub(crate) evictions: u64,
    pub(crate) saturations: u64,
    pub(crate) max_probes: usize,
}

pub(super) struct Shard {
    id: usize,
    entries: Vec<Entry>,
    clock: Vec<ClockEntry>,
    index: BTreeMap<EntryKey, usize>,
    hand: usize,
    /// How many of `entries` are raw frames.
    pub(crate) frames: usize,
    pub(crate) resident: u64,
    pub(crate) decoded: u64,
    pub(crate) pinned: u64,
    pub(crate) dirty: u64,
    pub(crate) counters: ShardCounters,
}

impl Shard {
    pub(crate) fn new(id: usize) -> Self {
        Self {
            id,
            entries: Vec::new(),
            clock: Vec::new(),
            index: BTreeMap::new(),
            hand: 0,
            frames: 0,
            resident: 0,
            decoded: 0,
            pinned: 0,
            dirty: 0,
            counters: ShardCounters::default(),
        }
    }

    /// The frame's bytes, only at the exact generation requested; a frame of
    /// an older generation of the slot is dropped.
    pub(crate) fn lookup(&mut self, key: FrameKey, generation: u64) -> Option<Arc<[u8]>> {
        let Some((at, frame)) = self.resident(&key) else {
            self.counters.misses += 1;
            return None;
        };
        if !frame_lookup_matches(frame.identity(), identity(key.slot, generation)) {
            let held = frame.held();
            self.counters.misses += 1;
            if !held {
                self.take_out(at);
            }
            return None;
        }
        let bytes = frame.bytes.clone();
        self.counters.hits += 1;
        if let Some((_, entry)) = self.resident_mut(&key) {
            entry.referenced = true;
        }
        Some(bytes)
    }

    /// Admits a frame, evicting cold entries until it fits the shard budget.
    pub(crate) fn insert(
        &mut self,
        envelope: &StorageBudgetEnvelope,
        frame: NewFrame,
        evicted: &mut Evicted,
    ) -> Result<(), Error> {
        let NewFrame {
            key,
            generation,
            bytes,
            dirty,
        } = frame;
        if let Some(&at) = self.index.get(&EntryKey::Frame(key)) {
            self.discard(at)?;
        }
        let size = usize_to_u64(bytes.len());
        self.make_room(envelope, StorageRequest::Resident(size), evicted)?;
        self.push(
            Entry::Frame(Frame {
                key,
                generation,
                bytes,
                dirty,
                pins: 0,
            }),
            dirty,
        );
        self.frames += 1;
        self.resident += size;
        if dirty {
            self.dirty += size;
        }
        Ok(())
    }

    /// Charges a decoded node, evicting cold entries until it fits beside
    /// the shard's frames.
    pub(super) fn charge(
        &mut self,
        envelope: &StorageBudgetEnvelope,
        node: NodeCharge,
        evicted: &mut Evicted,
    ) -> Result<(), Error> {
        let bytes = node.bytes;
        self.make_room(envelope, StorageRequest::Decoded(bytes), evicted)?;
        self.push(Entry::Node(node), false);
        self.decoded += bytes;
        Ok(())
    }

    /// Drops the charge of a node whose cache is closing.
    pub(super) fn discharge(&mut self, home: HomeId, cache: u64, page: PageRef) {
        if let Some(&at) = self.index.get(&node_key(home, cache, page)) {
            self.take_out(at);
        }
    }

    fn push(&mut self, entry: Entry, pinned: bool) {
        self.index.insert(entry.key(), self.entries.len());
        self.entries.push(entry);
        self.clock.push(ClockEntry {
            pinned,
            referenced: false,
            protected: false,
        });
    }

    /// Evicts until `request` fits, or refuses once nothing evictable is
    /// left. A request larger than the whole shard is refused with nothing
    /// evicted for it.
    fn make_room(
        &mut self,
        envelope: &StorageBudgetEnvelope,
        request: StorageRequest,
        evicted: &mut Evicted,
    ) -> Result<(), Error> {
        envelope.admit(&StorageUsage::default(), request)?;
        let mut probes = 0;
        // Readers can hit nodes as fast as they are spared: each entry earns
        // at most one reprieve per admission.
        let mut reprieves = self.entries.len();
        while !envelope.admits(&self.usage(), request) {
            let probe = match self.entries.is_empty() {
                true => return envelope.admit(&self.usage(), request),
                false => clock_probe(&mut self.clock, self.hand),
            };
            probes += probe.probes;
            self.record_probes(probes);
            let Some(victim) = probe.victim else {
                self.counters.saturations += 1;
                return Err(Error::CacheSaturated {
                    shard: self.id,
                    probes: probe.probes,
                });
            };
            if self.give_up(victim, reprieves > 0, evicted) {
                self.take_out(victim);
                self.counters.evictions += 1;
            } else {
                reprieves -= 1;
            }
            self.hand = self.next_place(victim);
        }
        Ok(())
    }

    /// Whether the entry at `at` leaves. A node read since the hand last
    /// passed is protected instead, as a referenced frame is: its hits mark
    /// only its typed cache, so the hand learns of them here.
    fn give_up(&mut self, at: usize, may_spare: bool, evicted: &mut Evicted) -> bool {
        let Some(Entry::Node(node)) = self.entries.get(at) else {
            return true;
        };
        let asked = if may_spare {
            Asked::IfUnused
        } else {
            Asked::Always
        };
        match (node.owner)(node.page, asked) {
            Released::Kept => {
                if let Some(entry) = self.clock.get_mut(at) {
                    entry.protected = true;
                }
                false
            }
            Released::Gone(node) => {
                evicted.extend(node);
                true
            }
        }
    }

    fn next_place(&self, at: usize) -> usize {
        if at + 1 < self.entries.len() {
            at + 1
        } else {
            0
        }
    }

    fn record_probes(&mut self, probes: usize) {
        self.counters.max_probes = self.counters.max_probes.max(probes);
    }

    fn usage(&self) -> StorageUsage {
        StorageUsage {
            resident: self.resident,
            decoded: self.decoded,
            pinned: self.pinned,
            dirty: self.dirty,
            wal_tail: 0,
        }
    }

    /// The position and frame resident under `key`. The index only names
    /// positions of `entries`, so a dangling one reads as not resident.
    fn resident(&self, key: &FrameKey) -> Option<(usize, &Frame)> {
        let &at = self.index.get(&EntryKey::Frame(*key))?;
        Some((at, self.entries.get(at)?.frame()?))
    }

    /// The frame and its CLOCK entry resident under `key`; `entries` and
    /// `clock` always have the same length.
    fn resident_mut(&mut self, key: &FrameKey) -> Option<(&mut Frame, &mut ClockEntry)> {
        let &at = self.index.get(&EntryKey::Frame(*key))?;
        match self.entries.get_mut(at)? {
            Entry::Frame(frame) => Some((frame, self.clock.get_mut(at)?)),
            Entry::Node(_) => None,
        }
    }

    /// Removes a frame that a newer write of the same slot replaces.
    fn discard(&mut self, at: usize) -> Result<(), Error> {
        let frame = self.entries.get(at).and_then(Entry::frame);
        if frame.is_some_and(|frame| frame.pins > 0) {
            return Err(Error::PinRefused {
                reason: "a pinned frame cannot be replaced",
            });
        }
        self.take_out(at);
        Ok(())
    }

    /// Removes the entry at `at` and its charges. The last entry takes its
    /// place, and the hand stays on the ring.
    fn take_out(&mut self, at: usize) {
        let entry = self.entries.swap_remove(at);
        self.clock.swap_remove(at);
        self.index.remove(&entry.key());
        if let Some(moved) = self.entries.get(at) {
            self.index.insert(moved.key(), at);
        }
        match entry {
            Entry::Frame(frame) => {
                self.frames -= 1;
                self.resident -= frame.size();
                if frame.dirty {
                    self.dirty -= frame.size();
                }
                self.pinned -= frame.pinned_size();
            }
            Entry::Node(node) => self.decoded -= node.bytes,
        }
        if self.hand >= self.entries.len() {
            self.hand = 0;
        }
    }

    /// Forgets a frame outright (its page was retired); returns the pinned
    /// bytes that leave with it.
    pub(crate) fn remove(&mut self, key: FrameKey) -> u64 {
        let Some((at, frame)) = self.resident(&key) else {
            return 0;
        };
        let released = frame.pinned_size();
        self.take_out(at);
        released
    }

    /// Drops every frame of `home`; returns the pinned bytes released.
    pub(crate) fn forget(&mut self, home: HomeId) -> u64 {
        let keys: Vec<FrameKey> = self
            .entries
            .iter()
            .filter_map(Entry::frame)
            .filter(|frame| frame.key.home == home)
            .map(|frame| frame.key)
            .collect();
        keys.into_iter().map(|key| self.remove(key)).sum()
    }

    pub(crate) fn mark_clean(&mut self, key: FrameKey, generation: u64) {
        let Some((frame, entry)) = self.resident_mut(&key) else {
            return;
        };
        if frame.generation != generation || !frame.dirty {
            return;
        }
        frame.dirty = false;
        entry.pinned = frame.held();
        let cleaned = frame.size();
        self.dirty -= cleaned;
    }

    /// How many pins the resident frame at `generation` holds.
    pub(super) fn pins_of(&self, key: FrameKey, generation: u64) -> Option<u32> {
        let (_, frame) = self.resident(&key)?;
        (frame.generation == generation).then_some(frame.pins)
    }

    /// Pins a resident frame at `generation`; `Some(true)` on its first pin.
    pub(crate) fn pin(&mut self, key: FrameKey, generation: u64) -> Option<bool> {
        let (frame, entry) = self.resident_mut(&key)?;
        if frame.generation != generation {
            return None;
        }
        frame.pins += 1;
        entry.pinned = true;
        let first = frame.pins == 1;
        let size = frame.size();
        if first {
            self.pinned += size;
        }
        Some(first)
    }

    /// Releases one pin of the frame at `generation`; returns the size
    /// released when it was the last. A pin whose frame was retired (and
    /// whose slot may now hold a newer generation) releases nothing.
    pub(crate) fn unpin(&mut self, key: FrameKey, generation: u64) -> u64 {
        let Some((frame, entry)) = self.resident_mut(&key) else {
            return 0;
        };
        if frame.generation != generation || frame.pins == 0 {
            return 0;
        }
        frame.pins -= 1;
        entry.pinned = frame.held();
        if frame.pins > 0 {
            return 0;
        }
        let size = frame.size();
        self.pinned -= size;
        size
    }

    /// The bytes of `home`'s dirty frames, by slot.
    pub(crate) fn dirty_frames(&self, home: HomeId) -> Vec<(u64, u64, Arc<[u8]>)> {
        self.entries
            .iter()
            .filter_map(Entry::frame)
            .filter(|frame| frame.dirty && frame.key.home == home)
            .map(|frame| (frame.key.slot, frame.generation, frame.bytes.clone()))
            .collect()
    }
}
