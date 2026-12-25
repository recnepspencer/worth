//! Transient single-pass decoded view of `WRSTPIX2` for one checkpoint.
//!
//! Reads the directory and external children section sequentially once (one
//! `read_range` up to `BULK_READ_CHUNK`, or sequential chunks above it),
//! decodes and CRC-checks every directory block once, and drops on return so
//! cold-open and steady-state memory remain `O(1)`.

use std::collections::BTreeMap;

use worth_id::usize_to_u64;

use crate::pages::disk_index::DiskIndex;
use crate::pages::index_wire::{
    block_wire_bytes, children_wire_bytes, decode_block, directory_bytes, verify_children_raw,
    DiskSlot, IndexContext, ENTRIES_PER_BLOCK, FULL_BLOCK_BYTES,
};
use crate::pages::table::Slot;
use crate::{Error, Media, PageRef};

/// Maximum bytes requested in one sequential `read_range` during checkpoint.
const BULK_READ_CHUNK: usize = 16 * 1024 * 1024;
/// Directory blocks decoded per sequential read when the index exceeds one chunk.
const DIR_BATCH_BLOCKS: u64 = 4096;

/// Live page metadata resolved during checkpoint reachability.
pub(super) enum LiveLookup<'a> {
    Overlay(&'a [PageRef]),
    Disk(DiskSlot),
}

/// Decoded on-disk directory slots and raw external children section.
pub(super) struct CheckpointSnapshot {
    name: String,
    ctx: Option<IndexContext>,
    slots: Vec<DiskSlot>,
    children: Vec<u8>,
}

impl CheckpointSnapshot {
    pub(super) fn load(disk: Option<&DiskIndex>, media: &dyn Media) -> Result<Self, Error> {
        let Some(disk) = disk else {
            return Ok(Self {
                name: String::new(),
                ctx: None,
                slots: Vec::new(),
                children: Vec::new(),
            });
        };
        let slot_count = usize::try_from(disk.slot_count).map_err(|_| Error::Exhausted)?;
        let dir_bytes = directory_bytes(disk.slot_count)?;
        let total_bytes = dir_bytes
            .checked_add(disk.children_bytes)
            .ok_or(Error::Exhausted)?;
        let mut slots = Vec::with_capacity(slot_count);
        let children = if total_bytes == 0 {
            Vec::new()
        } else if total_bytes <= usize_to_u64(BULK_READ_CHUNK) {
            let total_len = usize::try_from(total_bytes).map_err(|_| Error::Exhausted)?;
            let dir_len = usize::try_from(dir_bytes).map_err(|_| Error::Exhausted)?;
            let mut raw = media.read_range(&disk.name, disk.entries_offset, total_len)?;
            decode_directory_blocks(disk, &raw, 0, total_blocks(disk), &mut slots)?;
            raw.split_off(dir_len)
        } else {
            decode_directory_chunked(disk, media, &mut slots)?;
            read_children_chunked(disk, media)?
        };
        Ok(Self {
            name: disk.name.clone(),
            ctx: Some(disk.ctx),
            slots,
            children,
        })
    }

    pub(super) fn disk_slots(&self) -> &[DiskSlot] {
        &self.slots
    }

    pub(super) fn disk_slot_count(&self) -> u64 {
        usize_to_u64(self.slots.len())
    }

    pub(super) fn verify_live<'a>(
        &'a self,
        overlay: &'a BTreeMap<u64, (u64, Slot)>,
        page: PageRef,
    ) -> Result<LiveLookup<'a>, Error> {
        let missing = || Error::PageMissing {
            slot: page.slot(),
            generation: page.generation(),
        };
        let stale = |current| Error::StaleGeneration {
            slot: page.slot(),
            presented: page.generation(),
            current,
        };
        if let Some((_, state)) = overlay.get(&page.slot()) {
            return match state {
                Slot::Live(live) if live.generation == page.generation() => {
                    Ok(LiveLookup::Overlay(&live.children))
                }
                Slot::Live(live) => Err(stale(live.generation)),
                Slot::Free { generation: g } | Slot::Retired { generation: g }
                    if *g != page.generation() =>
                {
                    Err(stale(*g))
                }
                Slot::Free { .. } | Slot::Retired { .. } => Err(missing()),
            };
        }
        let idx = usize::try_from(page.slot()).map_err(|_| missing())?;
        let Some(&entry) = self.slots.get(idx) else {
            return Err(missing());
        };
        if entry.live && entry.generation == page.generation() {
            return Ok(LiveLookup::Disk(entry));
        }
        Err(if entry.live || entry.generation != page.generation() {
            stale(entry.generation)
        } else {
            missing()
        })
    }

    /// Slices and CRC-authenticates the external children body for a disk slot.
    pub(super) fn children_body_checked(&self, slot: u64, entry: DiskSlot) -> Result<&[u8], Error> {
        let raw = self.children_raw(entry)?;
        let ctx = self
            .ctx
            .ok_or_else(|| Error::corrupt(&self.name, 0, "missing index context"))?;
        verify_children_raw(
            &self.name,
            (slot, entry.generation),
            raw,
            entry.child_count,
            ctx,
        )?;
        raw.get(..raw.len().saturating_sub(4))
            .ok_or_else(|| Error::corrupt(&self.name, 0, "short children record"))
    }

    /// Slices the external children body for a slot whose CRC was already verified.
    pub(super) fn children_body_verified(&self, entry: DiskSlot) -> Result<&[u8], Error> {
        let raw = self.children_raw(entry)?;
        raw.get(..raw.len().saturating_sub(4))
            .ok_or_else(|| Error::corrupt(&self.name, 0, "short children record"))
    }

    fn children_raw(&self, entry: DiskSlot) -> Result<&[u8], Error> {
        let len = children_wire_bytes(&self.name, entry.child_count)?;
        let start = usize::try_from(entry.child_offset)
            .map_err(|_| Error::corrupt(&self.name, 0, "children offset"))?;
        let end = start
            .checked_add(len)
            .ok_or_else(|| Error::corrupt(&self.name, 0, "children end"))?;
        self.children
            .get(start..end)
            .ok_or_else(|| Error::corrupt(&self.name, 0, "short children record"))
    }
}

fn total_blocks(disk: &DiskIndex) -> u64 {
    disk.slot_count.div_ceil(usize_to_u64(ENTRIES_PER_BLOCK))
}

fn decode_directory_blocks(
    disk: &DiskIndex,
    raw: &[u8],
    first_block: u64,
    block_count: u64,
    out: &mut Vec<DiskSlot>,
) -> Result<(), Error> {
    let mut pos = 0usize;
    for b in first_block..first_block + block_count {
        let count = disk.block_entries(b);
        let len = block_wire_bytes(count);
        let slice = raw
            .get(pos..pos + len)
            .ok_or_else(|| Error::corrupt(&disk.name, disk.entries_offset, "short block batch"))?;
        let decoded = decode_block(&disk.name, b, slice, count, disk.ctx, disk.children_bytes)?;
        if let Some(used) = decoded.get(..count) {
            out.extend_from_slice(used);
        }
        pos += len;
    }
    Ok(())
}

fn decode_directory_chunked(
    disk: &DiskIndex,
    media: &dyn Media,
    out: &mut Vec<DiskSlot>,
) -> Result<(), Error> {
    let blocks = total_blocks(disk);
    let mut block = 0u64;
    while block < blocks {
        let batch = (blocks - block).min(DIR_BATCH_BLOCKS);
        let offset = disk.entries_offset + block * usize_to_u64(FULL_BLOCK_BYTES);
        let batch_len: usize = (block..block + batch)
            .map(|b| block_wire_bytes(disk.block_entries(b)))
            .sum();
        let raw = media.read_range(&disk.name, offset, batch_len)?;
        decode_directory_blocks(disk, &raw, block, batch, out)?;
        block += batch;
    }
    Ok(())
}

fn read_children_chunked(disk: &DiskIndex, media: &dyn Media) -> Result<Vec<u8>, Error> {
    let total = usize::try_from(disk.children_bytes).map_err(|_| Error::Exhausted)?;
    let mut out = Vec::with_capacity(total);
    let mut read = 0u64;
    while read < disk.children_bytes {
        let rem = disk.children_bytes - read;
        let len =
            usize::try_from(rem.min(usize_to_u64(BULK_READ_CHUNK))).unwrap_or(BULK_READ_CHUNK);
        let chunk = media.read_range(&disk.name, disk.children_offset + read, len)?;
        out.extend_from_slice(&chunk);
        read += usize_to_u64(chunk.len());
    }
    Ok(out)
}
