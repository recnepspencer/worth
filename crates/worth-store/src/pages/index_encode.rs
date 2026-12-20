//! Streaming builder and wire encoder for `WRSTPIX2` page indexes with
//! ABA-safe tail trimming, `(home, index_id)`-bound re-authenticated children,
//! and strictly 4 KiB-bounded inline roots.

use std::collections::{BTreeMap, BTreeSet};

use worth_id::{u32_to_usize, usize_to_u64};

use crate::crc32c::checksum;
use crate::little_endian::LeWriter;
use crate::pages::disk_index::{ChildrenBuf, DiskIndex};
use crate::pages::index_cache::{BlockCache, ChildrenCache};
use crate::pages::index_wire::{
    children_wire_bytes, decode_children, directory_bytes, verify_children_raw, write_slot_entry,
    DiskSlot, IndexContext, InlineRoots, ENTRIES_PER_BLOCK, HEADER_BYTES, INDEX_MAGIC,
    MAX_INLINE_FREE_HINTS, MAX_INLINE_ROOT_CHILDREN, MAX_INLINE_ROOT_CHILDREN_TOTAL,
    MAX_ROOTS_BYTES, MIN_ROOT_RECORD_BYTES, SLOT_ENTRY_BYTES, TAG_BLOCK, TAG_CHILDREN, TAG_HEADER,
    TAG_ROOTS,
};
use crate::pages::table::{PublishedIndex, Slot};
use crate::pages::MAX_PAGE_CHILDREN;
use crate::{Error, Media, PageRef};

pub(super) struct IndexBuilder {
    ctx: IndexContext,
    slots: Vec<DiskSlot>,
    children: Vec<u8>,
    retiring_gens: Vec<(u64, u64)>,
}

pub(super) fn encode_table(
    disk: Option<&DiskIndex>,
    overlay: &BTreeMap<u64, (u64, Slot)>,
    meta: (u64, u64, u64),
    io: (&dyn Media, &ChildrenBuf),
    target: (String, IndexContext, &[PageRef], &BTreeSet<u64>),
) -> Result<(Vec<u8>, PublishedIndex), Error> {
    let (slot_count, min_new_generation, seq) = meta;
    let (media, buf) = io;
    let (name, ctx, roots, retiring) = target;
    let total = usize::try_from(slot_count).map_err(|_| Error::Exhausted)?;
    let mut build = IndexBuilder::with_capacity(ctx, total, retiring.len());
    let disk_slots = disk.map_or(0, |d| d.slot_count);
    if let Some(disk) = disk {
        disk.for_each_slot(media, |slot, entry| {
            if let Some((_, state)) = overlay.get(&slot) {
                build.push_overlay(slot, state, retiring)?;
            } else {
                build.push_disk(slot, entry, retiring, disk, media, buf)?;
            }
            Ok(())
        })?;
    }
    let fallback_gen = min_new_generation.saturating_sub(1);
    for slot in disk_slots..slot_count {
        match overlay.get(&slot) {
            Some((_, state)) => build.push_overlay(slot, state, retiring)?,
            None => build.slots.push(DiskSlot::free(fallback_gen)),
        }
    }
    build.finish(name, roots, min_new_generation, seq)
}

impl IndexBuilder {
    fn with_capacity(ctx: IndexContext, total: usize, retiring: usize) -> Self {
        Self {
            ctx,
            slots: Vec::with_capacity(total),
            children: Vec::new(),
            retiring_gens: Vec::with_capacity(retiring),
        }
    }

    fn append_children_crc(&mut self, (slot, generation): (u64, u64), start: usize) -> u64 {
        let body = self.children.get(start..).unwrap_or_default();
        let crc = checksum(&[
            TAG_CHILDREN,
            &self.ctx.home.to_bytes(),
            &self.ctx.index_id.to_le_bytes(),
            &slot.to_le_bytes(),
            &generation.to_le_bytes(),
            body,
        ]);
        self.children.extend_from_slice(&crc.to_le_bytes());
        usize_to_u64(start)
    }

    fn push_overlay(
        &mut self,
        slot: u64,
        state: &Slot,
        retiring: &BTreeSet<u64>,
    ) -> Result<(), Error> {
        match state {
            Slot::Free { generation } | Slot::Retired { generation } => {
                self.slots.push(DiskSlot::free(*generation));
            }
            Slot::Live(live) if retiring.contains(&slot) => {
                self.retiring_gens.push((slot, live.generation));
                self.slots.push(DiskSlot::free(live.generation));
            }
            Slot::Live(live) => {
                if live.children.len() > MAX_PAGE_CHILDREN {
                    return Err(Error::Exhausted);
                }
                let n = u32::try_from(live.children.len()).map_err(|_| Error::Exhausted)?;
                let off = if n > 0 {
                    let start = self.children.len();
                    for c in &live.children {
                        self.children.extend_from_slice(&c.to_bytes());
                    }
                    self.append_children_crc((slot, live.generation), start)
                } else {
                    0
                };
                self.slots
                    .push(DiskSlot::live(live.generation, live.len, n, off));
            }
        }
        Ok(())
    }

    fn push_disk(
        &mut self,
        slot: u64,
        entry: DiskSlot,
        retiring: &BTreeSet<u64>,
        disk: &DiskIndex,
        media: &dyn Media,
        buf: &ChildrenBuf,
    ) -> Result<(), Error> {
        if entry.live && retiring.contains(&slot) {
            self.retiring_gens.push((slot, entry.generation));
            self.slots.push(DiskSlot::free(entry.generation));
        } else if entry.live {
            let off = if entry.child_count > 0 {
                let raw = buf.read_raw(disk, media, entry)?;
                let id = (slot, entry.generation);
                verify_children_raw(&disk.name, id, &raw, entry.child_count, disk.ctx)?;
                let body = raw
                    .get(..raw.len().saturating_sub(4))
                    .ok_or_else(|| Error::corrupt(&disk.name, 0, "short children record"))?;
                let start = self.children.len();
                self.children.extend_from_slice(body);
                self.append_children_crc(id, start)
            } else {
                0
            };
            self.slots.push(DiskSlot::live(
                entry.generation,
                entry.len,
                entry.child_count,
                off,
            ));
        } else {
            self.slots.push(DiskSlot::free(entry.generation));
        }
        Ok(())
    }

    pub(super) fn finish(
        mut self,
        name: String,
        roots: &[PageRef],
        mut min_new_gen: u64,
        snapshot_seq: u64,
    ) -> Result<(Vec<u8>, PublishedIndex), Error> {
        // Trim only trailing free slots whose generation can strictly advance
        // without overflowing `u64::MAX`. Record every trimmed `(slot, gen)` so
        // concurrent tail retention can restore authoritative overlay entries.
        let mut new_end = self.slots.len();
        let mut trimmed_slots = Vec::new();
        while let Some(entry) = new_end.checked_sub(1).and_then(|i| self.slots.get(i)) {
            if entry.live {
                break;
            }
            let Some(next_gen) = entry.generation.checked_add(1) else {
                break;
            };
            min_new_gen = min_new_gen.max(next_gen);
            new_end -= 1;
            trimmed_slots.push((usize_to_u64(new_end), entry.generation));
        }
        self.slots.truncate(new_end);
        let mut free_count = 0u64;
        let mut free_hints = Vec::with_capacity(MAX_INLINE_FREE_HINTS);
        for (slot, entry) in self.slots.iter().enumerate() {
            if !entry.live {
                free_count += 1;
                if entry.generation < u64::MAX && free_hints.len() < MAX_INLINE_FREE_HINTS {
                    free_hints.push((usize_to_u64(slot), entry.generation));
                }
            }
        }
        let root_entries = self.select_inline_roots(&name, roots, free_hints.len())?;
        let (bytes, entries_offset, children_offset) = encode_wrstpix2(
            self.ctx,
            &self.slots,
            (min_new_gen, free_count),
            (&root_entries, &free_hints),
            &self.children,
        )?;
        let counts = (usize_to_u64(self.slots.len()), min_new_gen, free_count);
        let layout = (
            entries_offset,
            children_offset,
            usize_to_u64(self.children.len()),
        );
        let caches = (
            BlockCache::from_slots(&self.slots),
            ChildrenCache::from_published(
                &name,
                self.ctx,
                &self.slots,
                &self.children,
                &root_entries,
            )?,
        );
        let disk = DiskIndex::from_published(name, self.ctx, counts, layout, root_entries, caches);
        Ok((
            bytes,
            PublishedIndex {
                disk,
                snapshot_seq,
                retiring_gens: self.retiring_gens,
                trimmed_slots,
            },
        ))
    }

    fn child_raw(&self, name: &str, entry: DiskSlot) -> Result<&[u8], Error> {
        let start = usize::try_from(entry.child_offset).map_err(|_| Error::Exhausted)?;
        let len = children_wire_bytes(name, entry.child_count)?;
        self.children
            .get(start..start + len)
            .ok_or_else(|| Error::corrupt(name, entry.child_offset, "short root child"))
    }

    /// Validates every manifest root and packs as many as fit within the
    /// `<= 4 KiB` prefix budget (metadata first, then bounded inline children).
    fn select_inline_roots(
        &self,
        name: &str,
        roots: &[PageRef],
        hint_count: usize,
    ) -> Result<InlineRoots, Error> {
        let mut validated: BTreeMap<u64, DiskSlot> = BTreeMap::new();
        for root in roots {
            let missing = || Error::PageMissing {
                slot: root.slot(),
                generation: root.generation(),
            };
            let idx = usize::try_from(root.slot()).map_err(|_| missing())?;
            let entry = self
                .slots
                .get(idx)
                .copied()
                .filter(|e| e.live && e.generation == root.generation())
                .ok_or_else(missing)?;
            if entry.child_count > 0 {
                let raw = self.child_raw(name, entry)?;
                verify_children_raw(
                    name,
                    (root.slot(), entry.generation),
                    raw,
                    entry.child_count,
                    self.ctx,
                )?;
            }
            validated.insert(root.slot(), entry);
        }
        let section_budget = MAX_ROOTS_BYTES.saturating_sub(8 + hint_count * 16);
        let max_roots = section_budget / MIN_ROOT_RECORD_BYTES;
        let mut selected: InlineRoots = validated
            .iter()
            .take(max_roots)
            .map(|(&slot, &entry)| (slot, (entry, None)))
            .collect();
        let mut child_budget =
            section_budget.saturating_sub(selected.len() * MIN_ROOT_RECORD_BYTES);
        let mut inlined = 0usize;
        for (&slot, (entry, inline)) in &mut selected {
            if entry.child_count == 0 {
                *inline = Some(Vec::new());
                continue;
            }
            let (count, bytes_needed) = (
                u32_to_usize(entry.child_count),
                u32_to_usize(entry.child_count).saturating_mul(16),
            );
            if count <= MAX_INLINE_ROOT_CHILDREN
                && inlined + count <= MAX_INLINE_ROOT_CHILDREN_TOTAL
                && bytes_needed <= child_budget
            {
                let raw = self.child_raw(name, *entry)?;
                let decoded = decode_children(
                    name,
                    (slot, entry.generation),
                    raw,
                    entry.child_count,
                    self.ctx,
                )?;
                inlined += decoded.len();
                child_budget -= bytes_needed;
                *inline = Some(decoded);
            }
        }
        Ok(selected)
    }
}

fn encode_wrstpix2(
    ctx: IndexContext,
    slots: &[DiskSlot],
    (min_new_generation, free_count): (u64, u64),
    (roots, free_hints): (&InlineRoots, &[(u64, u64)]),
    children_section: &[u8],
) -> Result<(Vec<u8>, u64, u64), Error> {
    let slot_count = usize_to_u64(slots.len());
    let root_count = u32::try_from(roots.len()).map_err(|_| Error::Exhausted)?;
    let (home_bytes, idx_bytes) = (ctx.home.to_bytes(), ctx.index_id.to_le_bytes());
    let roots_encoded = if roots.is_empty() && free_hints.is_empty() {
        Vec::new()
    } else {
        let mut rbuf = LeWriter::default();
        for (&slot, (entry, inline_children)) in roots {
            rbuf.u64(slot);
            write_slot_entry(&mut rbuf, *entry);
            match inline_children {
                Some(children) => {
                    rbuf.u8(1);
                    children.iter().for_each(|c| {
                        rbuf.bytes(&c.to_bytes());
                    });
                }
                None => {
                    rbuf.u8(0);
                }
            }
        }
        rbuf.count(free_hints.len())?;
        for &(slot, generation) in free_hints {
            rbuf.u64(slot).u64(generation);
        }
        let rcrc = checksum(&[TAG_ROOTS, &home_bytes, &idx_bytes, rbuf.as_bytes()]);
        rbuf.u32(rcrc);
        rbuf.finish()
    };
    if roots_encoded.len() > MAX_ROOTS_BYTES {
        return Err(Error::Exhausted);
    }
    let roots_bytes = u32::try_from(roots_encoded.len()).map_err(|_| Error::Exhausted)?;
    let children_bytes = usize_to_u64(children_section.len());
    let entries_offset = usize_to_u64(HEADER_BYTES) + u64::from(roots_bytes);
    let children_offset = entries_offset + directory_bytes(slot_count)?;
    let total_len =
        usize::try_from(children_offset + children_bytes).map_err(|_| Error::Exhausted)?;
    let mut writer = LeWriter::with_capacity(total_len);
    writer
        .bytes(INDEX_MAGIC)
        .u64(slot_count)
        .u64(min_new_generation)
        .u64(free_count)
        .u32(root_count)
        .u32(roots_bytes)
        .u64(children_bytes)
        .u64(ctx.index_id);
    let header_crc = checksum(&[TAG_HEADER, &home_bytes, writer.as_bytes()]);
    writer.u32(header_crc);
    writer.bytes(&roots_encoded);
    let mut block_buf = LeWriter::with_capacity(ENTRIES_PER_BLOCK * SLOT_ENTRY_BYTES);
    for (idx, chunk) in slots.chunks(ENTRIES_PER_BLOCK).enumerate() {
        let block_id = usize_to_u64(idx).to_le_bytes();
        block_buf.clear();
        for &entry in chunk {
            write_slot_entry(&mut block_buf, entry);
        }
        let bcrc = checksum(&[
            TAG_BLOCK,
            &home_bytes,
            &idx_bytes,
            &block_id,
            block_buf.as_bytes(),
        ]);
        writer.bytes(block_buf.as_bytes()).u32(bcrc);
    }
    writer.bytes(children_section);
    Ok((writer.finish(), entries_offset, children_offset))
}
