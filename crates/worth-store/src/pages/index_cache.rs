//! Strictly `O(1)`-bounded in-memory caches for `DiskIndex`:
//! - `BlockCache`: at most 16 leaf CoW index blocks (`<= 2,048` slots).
//! - `InternalCache`: at most 16 internal CoW index blocks.
//! - `ChildrenCache`: at most 64 slot child lists / 2,048 `PageRef`s.

use std::collections::VecDeque;

use worth_id::usize_to_u64;

use crate::pages::index_wire::{DiskSlot, InternalBlock, SLOTS_PER_LEAF};
use crate::PageRef;

pub(super) const BLOCK_CACHE_LIMIT: usize = 16;
pub(super) const INTERNAL_CACHE_LIMIT: usize = 16;
pub(super) const CHILDREN_CACHE_LIMIT: usize = 64;
pub(super) const CHILDREN_CACHE_REF_CAP: usize = 2_048;

#[derive(Clone, Default)]
pub(super) struct BlockCache {
    entries: Vec<(u64, [DiskSlot; SLOTS_PER_LEAF])>,
    next: usize,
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
        if self.entries.len() < BLOCK_CACHE_LIMIT {
            self.entries.push((group, entries));
        } else {
            if let Some(slot) = self.entries.get_mut(self.next) {
                *slot = (group, entries);
            }
            self.next = (self.next + 1) % BLOCK_CACHE_LIMIT;
        }
    }
}

#[derive(Clone, Default)]
pub(super) struct InternalCache {
    entries: Vec<(u64, u64, InternalBlock)>,
    next: usize,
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
        if self.entries.len() < INTERNAL_CACHE_LIMIT {
            self.entries.push((block_id, written_gen, block));
        } else {
            if let Some(slot) = self.entries.get_mut(self.next) {
                *slot = (block_id, written_gen, block);
            }
            self.next = (self.next + 1) % INTERNAL_CACHE_LIMIT;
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

#[derive(Clone, Default)]
pub(super) struct ChildrenCache {
    entries: VecDeque<(u64, u64, Vec<PageRef>)>,
    total_refs: usize,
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
        if len == 0 || len > CHILDREN_CACHE_REF_CAP {
            return;
        }
        if let Some(pos) = self.entries.iter().position(|(s, _, _)| *s == slot)
            && let Some((_, _, old)) = self.entries.remove(pos)
        {
            self.total_refs = self.total_refs.saturating_sub(old.len());
        }
        while self.entries.len() >= CHILDREN_CACHE_LIMIT
            || self.total_refs.saturating_add(len) > CHILDREN_CACHE_REF_CAP
        {
            let Some((_, _, evicted)) = self.entries.pop_front() else {
                break;
            };
            self.total_refs = self.total_refs.saturating_sub(evicted.len());
        }
        self.total_refs += len;
        self.entries.push_back((slot, generation, children));
    }
}
