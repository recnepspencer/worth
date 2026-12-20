//! Strictly `O(1)`-bounded in-memory caches for `DiskIndex`:
//! - `BlockCache`: at most 64 directory blocks (`<= 512` slots, ~16 KiB).
//! - `ChildrenCache`: at most 64 slot child lists / 2,048 `PageRef`s (~32 KiB),
//!   starting empty on cold open so `DiskIndex::open` allocates nothing extra.

use std::collections::VecDeque;

use worth_id::{u32_to_usize, usize_to_u64};

use crate::pages::index_wire::{
    children_wire_bytes, decode_children, DiskSlot, IndexContext, InlineRoots, ENTRIES_PER_BLOCK,
};
use crate::{Error, PageRef};

pub(super) const BLOCK_CACHE_LIMIT: usize = 64;
pub(super) const CHILDREN_CACHE_LIMIT: usize = 64;
pub(super) const CHILDREN_CACHE_REF_CAP: usize = 2_048;

#[derive(Default)]
pub(super) struct BlockCache {
    entries: Vec<(u64, [DiskSlot; ENTRIES_PER_BLOCK])>,
    next: usize,
}

impl BlockCache {
    pub(super) fn preallocated() -> Self {
        Self {
            entries: Vec::with_capacity(BLOCK_CACHE_LIMIT),
            next: 0,
        }
    }

    /// Seeds up to `BLOCK_CACHE_LIMIT` trailing blocks from just-published slots
    /// so post-checkpoint reads of warm frames avoid redundant index I/O.
    pub(super) fn from_slots(slots: &[DiskSlot]) -> Self {
        let total_blocks = slots.len().div_ceil(ENTRIES_PER_BLOCK);
        let start_block = total_blocks.saturating_sub(BLOCK_CACHE_LIMIT);
        let mut cache = Self {
            entries: Vec::with_capacity(total_blocks.saturating_sub(start_block)),
            next: 0,
        };
        for block in start_block..total_blocks {
            let mut arr = [DiskSlot::free(0); ENTRIES_PER_BLOCK];
            let base = block * ENTRIES_PER_BLOCK;
            let end = (base + ENTRIES_PER_BLOCK).min(slots.len());
            if let Some(src) = slots.get(base..end)
                && let Some(dst) = arr.get_mut(..src.len())
            {
                dst.copy_from_slice(src);
            }
            cache.insert(usize_to_u64(block), arr);
        }
        cache
    }

    pub(super) fn get(&self, block: u64) -> Option<&[DiskSlot; ENTRIES_PER_BLOCK]> {
        self.entries
            .iter()
            .find(|(b, _)| *b == block)
            .map(|(_, slots)| slots)
    }

    pub(super) fn slot(&self, slot: u64) -> Option<DiskSlot> {
        let per_block = usize_to_u64(ENTRIES_PER_BLOCK);
        let block = slot / per_block;
        let index = usize::try_from(slot % per_block).unwrap_or(0);
        self.get(block)
            .and_then(|entries| entries.get(index).copied())
    }

    pub(super) fn insert(&mut self, block: u64, entries: [DiskSlot; ENTRIES_PER_BLOCK]) {
        if let Some((_, existing)) = self.entries.iter_mut().find(|(b, _)| *b == block) {
            *existing = entries;
            return;
        }
        if self.entries.len() < BLOCK_CACHE_LIMIT {
            self.entries.push((block, entries));
        } else {
            if let Some(slot) = self.entries.get_mut(self.next) {
                *slot = (block, entries);
            }
            self.next = (self.next + 1) % BLOCK_CACHE_LIMIT;
        }
    }
}

#[derive(Default)]
pub(super) struct ChildrenCache {
    entries: VecDeque<(u64, u64, Vec<PageRef>)>,
    total_refs: usize,
}

impl ChildrenCache {
    pub(super) fn from_published(
        name: &str,
        ctx: IndexContext,
        slots: &[DiskSlot],
        children_section: &[u8],
        roots: &InlineRoots,
    ) -> Result<Self, Error> {
        let mut cache = Self::default();
        for (idx, &entry) in slots.iter().enumerate().rev() {
            if !entry.live || entry.child_count == 0 {
                continue;
            }
            let slot = usize_to_u64(idx);
            if roots.get(&slot).is_some_and(|(_, inline)| inline.is_some()) {
                continue;
            }
            if !cache.can_fit(u32_to_usize(entry.child_count)) {
                continue;
            }
            let start = usize::try_from(entry.child_offset).map_err(|_| Error::Exhausted)?;
            let len = children_wire_bytes(name, entry.child_count)?;
            let raw = start
                .checked_add(len)
                .and_then(|end| children_section.get(start..end))
                .ok_or_else(|| Error::corrupt(name, entry.child_offset, "short child cache"))?;
            let decoded =
                decode_children(name, (slot, entry.generation), raw, entry.child_count, ctx)?;
            cache.insert(slot, entry.generation, decoded);
        }
        Ok(cache)
    }

    pub(super) fn get(&self, slot: u64, generation: u64) -> Option<&[PageRef]> {
        self.entries
            .iter()
            .find(|(s, g, _)| *s == slot && *g == generation)
            .map(|(_, _, refs)| refs.as_slice())
    }

    pub(super) fn can_fit(&self, refs: usize) -> bool {
        self.entries.len() < CHILDREN_CACHE_LIMIT
            && self
                .total_refs
                .checked_add(refs)
                .is_some_and(|total| total <= CHILDREN_CACHE_REF_CAP)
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
