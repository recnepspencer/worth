//! Lazy handle onto a durable `WRSTPIX2` page index with single `<= 4 KiB`
//! cold-open prefix read, bounded block cache, and bounded on-demand children reads.

use std::collections::BTreeSet;

use worth_id::usize_to_u64;

use crate::pages::index_wire::{
    block_wire_bytes, children_wire_bytes, decode_block, decode_children, decode_header,
    decode_roots, DiskSlot, IndexContext, InlineRoots, ENTRIES_PER_BLOCK, FULL_BLOCK_BYTES,
    HEADER_BYTES, MAX_CHILDREN_RECORD_BYTES, MAX_PREFIX_BYTES, MAX_ROOTS_BYTES,
    MIN_ROOT_RECORD_BYTES,
};
use crate::{Error, Media, PageRef};

const BLOCK_CACHE_LIMIT: usize = 64;
const READ_WINDOW_BLOCKS: u64 = 16;
const SCAN_BATCH_BLOCKS: u64 = 256;
const CHILDREN_BUF_LIMIT: u64 = 8 * 1024 * 1024;

#[derive(Default)]
struct BlockCache {
    entries: Vec<(u64, [DiskSlot; ENTRIES_PER_BLOCK])>,
    next: usize,
}

impl BlockCache {
    fn preallocated() -> Self {
        Self {
            entries: Vec::with_capacity(BLOCK_CACHE_LIMIT),
            next: 0,
        }
    }

    fn get(&self, block: u64) -> Option<&[DiskSlot; ENTRIES_PER_BLOCK]> {
        self.entries
            .iter()
            .find(|(b, _)| *b == block)
            .map(|(_, slots)| slots)
    }

    fn slot(&self, slot: u64) -> Option<DiskSlot> {
        let per_block = usize_to_u64(ENTRIES_PER_BLOCK);
        let block = slot / per_block;
        let index = usize::try_from(slot % per_block).unwrap_or(0);
        self.get(block)
            .and_then(|entries| entries.get(index).copied())
    }

    fn insert(&mut self, block: u64, entries: [DiskSlot; ENTRIES_PER_BLOCK]) {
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

/// Transient checkpoint buffer for batched children reads; dropped on return.
pub(super) struct ChildrenBuf(Option<Vec<u8>>);

impl ChildrenBuf {
    pub(super) fn empty() -> Self {
        Self(None)
    }

    pub(super) fn read_raw(
        &self,
        disk: &DiskIndex,
        media: &dyn Media,
        entry: DiskSlot,
    ) -> Result<Vec<u8>, Error> {
        let len = children_wire_bytes(&disk.name, entry.child_count)?;
        if let Some(buf) = &self.0 {
            let start = usize::try_from(entry.child_offset)
                .map_err(|_| Error::corrupt(&disk.name, disk.children_offset, "child offset"))?;
            let end = start
                .checked_add(len)
                .ok_or_else(|| Error::corrupt(&disk.name, disk.children_offset, "child end"))?;
            let slice = buf
                .get(start..end)
                .ok_or_else(|| Error::corrupt(&disk.name, disk.children_offset, "short child"))?;
            return Ok(slice.to_vec());
        }
        disk.read_children_raw(media, entry)
    }

    pub(super) fn decode(
        &self,
        disk: &DiskIndex,
        media: &dyn Media,
        slot: u64,
        entry: DiskSlot,
    ) -> Result<Vec<PageRef>, Error> {
        if !entry.live || entry.child_count == 0 {
            return Ok(Vec::new());
        }
        let raw = self.read_raw(disk, media, entry)?;
        decode_children(
            &disk.name,
            (slot, entry.generation),
            &raw,
            entry.child_count,
            disk.ctx,
        )
    }
}

/// Lazy handle onto a durable `pages/index-<id>` file.
pub(super) struct DiskIndex {
    pub(super) name: String,
    pub(super) ctx: IndexContext,
    pub(super) slot_count: u64,
    pub(super) min_new_generation: u64,
    pub(super) free_count: u64,
    pub(super) entries_offset: u64,
    pub(super) children_offset: u64,
    pub(super) children_bytes: u64,
    pub(super) roots: InlineRoots,
    cache: BlockCache,
}

impl DiskIndex {
    /// Opens an existing `WRSTPIX2` file in a single `<= 4 KiB` prefix read.
    pub(super) fn open(
        media: &dyn Media,
        name: String,
        ctx: IndexContext,
        expected_roots: &[PageRef],
    ) -> Result<(Self, Vec<(u64, u64)>), Error> {
        let file_len = media
            .stat(&name)?
            .ok_or_else(|| Error::NotFound { name: name.clone() })?;
        if file_len < usize_to_u64(HEADER_BYTES) {
            return Err(Error::corrupt(&name, 0, "truncated WRSTPIX2 header"));
        }
        let max_prefix = usize_to_u64(MAX_PREFIX_BYTES);
        let initial_len = usize::try_from(file_len.min(max_prefix)).unwrap_or(MAX_PREFIX_BYTES);
        let prefix = media.read_range(&name, 0, initial_len)?;
        let header_slice = prefix
            .get(..HEADER_BYTES)
            .ok_or_else(|| Error::corrupt(&name, 0, "short WRSTPIX2 header"))?;
        let hdr = decode_header(&name, header_slice, file_len, ctx)?;
        let roots_end = usize::try_from(hdr.entries_offset)
            .map_err(|_| Error::corrupt(&name, 36, "roots section exceeds prefix"))?;
        let roots_slice = prefix
            .get(HEADER_BYTES..roots_end)
            .ok_or_else(|| Error::corrupt(&name, usize_to_u64(HEADER_BYTES), "short roots"))?;
        let (roots, free_hints) = decode_roots(&name, roots_slice, ctx, &hdr)?;

        let mut cache = BlockCache::preallocated();
        let per_block = usize_to_u64(ENTRIES_PER_BLOCK);
        let total_blocks = hdr.slot_count.div_ceil(per_block);
        let mut cursor = roots_end;
        for block in 0..total_blocks {
            let rem = hdr
                .slot_count
                .saturating_sub(block * per_block)
                .min(per_block);
            let count = usize::try_from(rem).unwrap_or(ENTRIES_PER_BLOCK);
            let len = block_wire_bytes(count);
            let Some(raw) = prefix.get(cursor..cursor + len) else {
                break;
            };
            let decoded = decode_block(&name, block, raw, count, ctx, hdr.children_bytes)?;
            cache.insert(block, decoded);
            cursor += len;
        }
        let distinct_expected: BTreeSet<u64> = expected_roots.iter().map(|r| r.slot()).collect();
        let max_inline_slots =
            MAX_ROOTS_BYTES.saturating_sub(8 + free_hints.len() * 16) / MIN_ROOT_RECORD_BYTES;
        let overflow_possible = distinct_expected.len() > max_inline_slots
            && hdr
                .roots_bytes
                .saturating_add(usize_to_u64(MIN_ROOT_RECORD_BYTES))
                > usize_to_u64(MAX_ROOTS_BYTES);
        for expected in expected_roots {
            if let Some((entry, _)) = roots.get(&expected.slot()) {
                if !entry.live || entry.generation != expected.generation() {
                    return Err(Error::corrupt(
                        &name,
                        usize_to_u64(HEADER_BYTES),
                        "manifest root mismatched in WRSTPIX2",
                    ));
                }
            } else if !overflow_possible || expected.slot() >= hdr.slot_count {
                return Err(Error::corrupt(
                    &name,
                    usize_to_u64(HEADER_BYTES),
                    "manifest root absent or out of bounds in WRSTPIX2",
                ));
            } else if let Some(entry) = cache.slot(expected.slot())
                && (!entry.live || entry.generation != expected.generation())
            {
                return Err(Error::corrupt(
                    &name,
                    usize_to_u64(HEADER_BYTES),
                    "manifest overflow root mismatched in WRSTPIX2 directory",
                ));
            }
        }
        Ok((
            Self {
                name,
                ctx,
                slot_count: hdr.slot_count,
                min_new_generation: hdr.min_new_generation,
                free_count: hdr.free_count,
                entries_offset: hdr.entries_offset,
                children_offset: hdr.children_offset,
                children_bytes: hdr.children_bytes,
                roots,
                cache,
            },
            free_hints,
        ))
    }

    pub(super) fn from_published(
        name: String,
        ctx: IndexContext,
        counts: (u64, u64, u64),
        layout: (u64, u64, u64),
        roots: InlineRoots,
    ) -> Self {
        let (slot_count, min_new_generation, free_count) = counts;
        let (entries_offset, children_offset, children_bytes) = layout;
        Self {
            name,
            ctx,
            slot_count,
            min_new_generation,
            free_count,
            entries_offset,
            children_offset,
            children_bytes,
            roots,
            cache: BlockCache::default(),
        }
    }

    pub(super) fn open_children_buf(&self, media: &dyn Media) -> Result<ChildrenBuf, Error> {
        if self.children_bytes == 0 || self.children_bytes > CHILDREN_BUF_LIMIT {
            return Ok(ChildrenBuf::empty());
        }
        let len = usize::try_from(self.children_bytes).map_err(|_| Error::Exhausted)?;
        let bytes = media.read_range(&self.name, self.children_offset, len)?;
        Ok(ChildrenBuf(Some(bytes)))
    }

    pub(super) fn root_children(&self, slot: u64) -> Option<&[PageRef]> {
        self.roots
            .get(&slot)
            .and_then(|(_, children)| children.as_deref())
    }

    pub(super) fn slot(&mut self, media: &dyn Media, slot: u64) -> Result<Option<DiskSlot>, Error> {
        if slot >= self.slot_count {
            return Ok(None);
        }
        if let Some(&(entry, _)) = self.roots.get(&slot) {
            return Ok(Some(entry));
        }
        let per_block = usize_to_u64(ENTRIES_PER_BLOCK);
        let block = slot / per_block;
        let index = usize::try_from(slot % per_block).unwrap_or(0);
        if let Some(entries) = self.cache.get(block) {
            return Ok(entries.get(index).copied());
        }
        self.load_window(media, block)?;
        Ok(self
            .cache
            .get(block)
            .and_then(|entries| entries.get(index).copied()))
    }

    pub(super) fn read_children_raw(
        &self,
        media: &dyn Media,
        entry: DiskSlot,
    ) -> Result<Vec<u8>, Error> {
        let len = children_wire_bytes(&self.name, entry.child_count)?;
        if len > MAX_CHILDREN_RECORD_BYTES
            || entry
                .child_offset
                .checked_add(usize_to_u64(len))
                .is_none_or(|end| end > self.children_bytes)
        {
            return Err(Error::corrupt(
                &self.name,
                self.children_offset,
                "children record out of bounds",
            ));
        }
        let offset = self
            .children_offset
            .checked_add(entry.child_offset)
            .ok_or_else(|| Error::corrupt(&self.name, self.children_offset, "children offset"))?;
        media.read_range(&self.name, offset, len)
    }

    pub(super) fn for_each_slot(
        &self,
        media: &dyn Media,
        mut visit: impl FnMut(u64, DiskSlot) -> Result<(), Error>,
    ) -> Result<(), Error> {
        let per_block = usize_to_u64(ENTRIES_PER_BLOCK);
        let total_blocks = self.slot_count.div_ceil(per_block);
        let mut block = 0u64;
        while block < total_blocks {
            let batch_blocks = (total_blocks - block).min(SCAN_BATCH_BLOCKS);
            let start_offset = self.entries_offset + block * usize_to_u64(FULL_BLOCK_BYTES);
            let batch_len: usize = (block..block + batch_blocks)
                .map(|b| block_wire_bytes(self.block_entries(b)))
                .sum();
            let raw = media.read_range(&self.name, start_offset, batch_len)?;
            let mut pos = 0usize;
            for b in block..block + batch_blocks {
                let count = self.block_entries(b);
                let len = block_wire_bytes(count);
                let slice = raw
                    .get(pos..pos + len)
                    .ok_or_else(|| Error::corrupt(&self.name, start_offset, "short block batch"))?;
                let entries =
                    decode_block(&self.name, b, slice, count, self.ctx, self.children_bytes)?;
                let base_slot = b * per_block;
                for (i, &entry) in entries.iter().take(count).enumerate() {
                    visit(base_slot + usize_to_u64(i), entry)?;
                }
                pos += len;
            }
            block += batch_blocks;
        }
        Ok(())
    }

    fn block_entries(&self, block: u64) -> usize {
        let per_block = usize_to_u64(ENTRIES_PER_BLOCK);
        let rem = self
            .slot_count
            .saturating_sub(block * per_block)
            .min(per_block);
        usize::try_from(rem).unwrap_or(ENTRIES_PER_BLOCK)
    }

    fn load_window(&mut self, media: &dyn Media, block: u64) -> Result<(), Error> {
        let per_block = usize_to_u64(ENTRIES_PER_BLOCK);
        let total_blocks = self.slot_count.div_ceil(per_block);
        let start = (block / READ_WINDOW_BLOCKS) * READ_WINDOW_BLOCKS;
        let end = (start + READ_WINDOW_BLOCKS).min(total_blocks);
        let start_offset = self.entries_offset + start * usize_to_u64(FULL_BLOCK_BYTES);
        let total_len: usize = (start..end)
            .map(|b| block_wire_bytes(self.block_entries(b)))
            .sum();
        let raw = media.read_range(&self.name, start_offset, total_len)?;
        let mut pos = 0usize;
        for b in start..end {
            let count = self.block_entries(b);
            let len = block_wire_bytes(count);
            let slice = raw
                .get(pos..pos + len)
                .ok_or_else(|| Error::corrupt(&self.name, start_offset, "short block window"))?;
            let decoded = decode_block(&self.name, b, slice, count, self.ctx, self.children_bytes)?;
            self.cache.insert(b, decoded);
            pos += len;
        }
        Ok(())
    }
}
