//! Bounded per-open index metadata, sized from the same envelope as
//! the pool. These decoded index structures live outside the frame CLOCK.

use std::collections::VecDeque;

use worth_id::usize_to_u64;

use crate::pages::index_wire::{DiskSlot, InternalBlock, SLOTS_PER_LEAF};
use crate::PageRef;

/// One leaf/internal pair and four child lists per 4 MiB. Even the
/// smallest cache can remember a lookup. Bound linear scans and the
/// checkpoint's off-lock cache snapshot independently of database size.
pub(super) fn empty(
    envelope: crate::StorageBudgetEnvelope,
) -> (BlockCache, InternalCache, ChildrenCache) {
    let blocks = usize::try_from((envelope.cache_bytes() / (4 << 20)).clamp(1, 64)).unwrap_or(64);
    (
        BlockCache {
            limit: blocks,
            entries: Vec::new(),
            next: 0,
        },
        InternalCache {
            limit: blocks,
            entries: Vec::new(),
            next: 0,
        },
        ChildrenCache {
            lists: 4 * blocks,
            refs: 128 * blocks,
            entries: VecDeque::new(),
            total_refs: 0,
        },
    )
}

#[derive(Clone)]
pub(super) struct BlockCache {
    entries: Vec<(u64, [DiskSlot; SLOTS_PER_LEAF])>,
    next: usize,
    limit: usize,
}

impl BlockCache {
    pub(super) fn get(&self, group: u64) -> Option<&[DiskSlot; SLOTS_PER_LEAF]> {
        self.entries
            .iter()
            .find(|(g, _)| *g == group)
            .map(|(_, slots)| slots)
    }

    pub(super) fn slot(&self, slot: u64) -> Option<DiskSlot> {
        let per_leaf = usize_to_u64(SLOTS_PER_LEAF);
        let group = slot / per_leaf;
        let index = usize::try_from(slot % per_leaf).unwrap_or(0);
        self.get(group)
            .and_then(|entries| entries.get(index).copied())
    }

    pub(super) fn insert(&mut self, group: u64, entries: [DiskSlot; SLOTS_PER_LEAF]) {
        if let Some((_, existing)) = self.entries.iter_mut().find(|(g, _)| *g == group) {
            *existing = entries;
            return;
        }
        if self.entries.len() < self.limit {
            self.entries.push((group, entries));
        } else {
            if let Some(slot) = self.entries.get_mut(self.next) {
                *slot = (group, entries);
            }
            self.next = (self.next + 1) % self.limit;
        }
    }
}

#[derive(Clone)]
pub(super) struct InternalCache {
    entries: Vec<(u64, u64, InternalBlock)>,
    next: usize,
    limit: usize,
}

impl InternalCache {
    pub(super) fn get(&self, block_id: u64, written_gen: u64) -> Option<&InternalBlock> {
        self.entries
            .iter()
            .find(|(id, generation, _)| *id == block_id && *generation == written_gen)
            .map(|(_, _, blk)| blk)
    }

    pub(super) fn insert(&mut self, block_id: u64, written_gen: u64, block: InternalBlock) {
        if let Some((_, _, existing)) = self
            .entries
            .iter_mut()
            .find(|(id, generation, _)| *id == block_id && *generation == written_gen)
        {
            *existing = block;
            return;
        }
        if self.entries.len() < self.limit {
            self.entries.push((block_id, written_gen, block));
        } else {
            if let Some(slot) = self.entries.get_mut(self.next) {
                *slot = (block_id, written_gen, block);
            }
            self.next = (self.next + 1) % self.limit;
        }
    }

    pub(super) fn merge(&mut self, other: &Self) {
        for &(block_id, written_gen, ref blk) in &other.entries {
            if self.get(block_id, written_gen).is_none() {
                self.insert(block_id, written_gen, blk.clone());
            }
        }
    }
}

#[derive(Clone)]
pub(super) struct ChildrenCache {
    entries: VecDeque<(u64, u64, Vec<PageRef>)>,
    total_refs: usize,
    lists: usize,
    refs: usize,
}

impl ChildrenCache {
    pub(super) fn get(&self, slot: u64, generation: u64) -> Option<&[PageRef]> {
        self.entries
            .iter()
            .find(|(s, g, _)| *s == slot && *g == generation)
            .map(|(_, _, refs)| refs.as_slice())
    }

    pub(super) fn insert(&mut self, slot: u64, generation: u64, children: Vec<PageRef>) {
        let len = children.len();
        if len == 0 || len > self.refs {
            return;
        }
        if let Some(pos) = self.entries.iter().position(|(s, _, _)| *s == slot)
            && let Some((_, _, old)) = self.entries.remove(pos)
        {
            self.total_refs = self.total_refs.saturating_sub(old.len());
        }
        while self.entries.len() >= self.lists || self.total_refs.saturating_add(len) > self.refs {
            let Some((_, _, evicted)) = self.entries.pop_front() else {
                break;
            };
            self.total_refs = self.total_refs.saturating_sub(evicted.len());
        }
        self.total_refs += len;
        self.entries.push_back((slot, generation, children));
    }
}
