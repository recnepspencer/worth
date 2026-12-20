//! Wire layout and authenticated decoders for the `WRSTPIX2` page index:
//! `(home, index_id)`-bound domain-separated CRC32C-checked header, strictly
//! 4 KiB-bounded inline manifest roots + free-slot hints, 8-entry
//! position-bound directory blocks, and `(slot, generation)`-bound children.

use std::collections::{BTreeMap, BTreeSet};

use worth_id::{u32_to_usize, usize_to_u64, HomeId};

use super::{MAX_PAGE_BYTES, MAX_PAGE_CHILDREN};
use crate::crc32c::checksum;
use crate::little_endian::{LeReader, LeWriter};
use crate::{Error, PageRef};

pub(super) const INDEX_MAGIC: &[u8; 8] = b"WRSTPIX2";
pub(super) const TAG_HEADER: &[u8; 8] = b"WPIX2H\0\0";
pub(super) const TAG_ROOTS: &[u8; 8] = b"WPIX2R\0\0";
pub(super) const TAG_BLOCK: &[u8; 8] = b"WPIX2B\0\0";
pub(super) const TAG_CHILDREN: &[u8; 8] = b"WPIX2C\0\0";

pub(super) const HEADER_BYTES: usize = 60;
pub(super) const MAX_PREFIX_BYTES: usize = 4096;
pub(super) const MAX_ROOTS_BYTES: usize = MAX_PREFIX_BYTES - HEADER_BYTES;
pub(super) const SLOT_ENTRY_BYTES: usize = 24;
pub(super) const ENTRIES_PER_BLOCK: usize = 8;
pub(super) const BLOCK_CRC_BYTES: usize = 4;
pub(super) const FULL_BLOCK_BYTES: usize = ENTRIES_PER_BLOCK * SLOT_ENTRY_BYTES + BLOCK_CRC_BYTES;
pub(super) const MAX_INLINE_FREE_HINTS: usize = 64;
pub(super) const MAX_INLINE_ROOT_CHILDREN: usize = 16;
pub(super) const MAX_INLINE_ROOT_CHILDREN_TOTAL: usize = 128;
pub(super) const MAX_CHILDREN_RECORD_BYTES: usize = MAX_PAGE_CHILDREN * 16 + 4;
pub(super) const MIN_ROOT_RECORD_BYTES: usize = 8 + SLOT_ENTRY_BYTES + 1;
const LIVE_BIT: u32 = 1 << 31;

/// Durable identity of one published page index, folded into every CRC to
/// defeat cross-checkpoint and cross-store record replay.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct IndexContext {
    pub(crate) home: HomeId,
    pub(crate) index_id: u64,
}

impl IndexContext {
    pub(super) fn new(home: HomeId, index_id: u64) -> Self {
        Self { home, index_id }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct DiskSlot {
    pub(super) generation: u64,
    pub(super) live: bool,
    pub(super) len: u32,
    pub(super) child_count: u32,
    pub(super) child_offset: u64,
}

impl DiskSlot {
    pub(super) fn free(generation: u64) -> Self {
        Self {
            generation,
            live: false,
            len: 0,
            child_count: 0,
            child_offset: 0,
        }
    }

    pub(super) fn live(generation: u64, len: u32, child_count: u32, child_offset: u64) -> Self {
        Self {
            generation,
            live: true,
            len,
            child_count,
            child_offset,
        }
    }
}

/// Manifest root directory metadata plus optional bounded inline children.
pub(super) type InlineRoots = BTreeMap<u64, (DiskSlot, Option<Vec<PageRef>>)>;

pub(super) struct ParsedHeader {
    pub(super) slot_count: u64,
    pub(super) min_new_generation: u64,
    pub(super) free_count: u64,
    pub(super) root_count: u32,
    pub(super) roots_bytes: u64,
    pub(super) entries_offset: u64,
    pub(super) children_offset: u64,
    pub(super) children_bytes: u64,
}

fn checked_domain<'a>(
    name: &'a str,
    bytes: &'a [u8],
    prefix: &[&[u8]],
) -> Result<LeReader<'a>, Error> {
    let Some((body, crc)) = bytes.split_last_chunk::<4>() else {
        return Err(Error::corrupt(name, 0, "shorter than its checksum"));
    };
    let mut parts: [&[u8]; 6] = [&[]; 6];
    let n = prefix.len();
    for (dst, &src) in parts.iter_mut().zip(prefix.iter()) {
        *dst = src;
    }
    if let Some(slot) = parts.get_mut(n) {
        *slot = body;
    }
    let slice = parts.get(..=n).unwrap_or_default();
    if checksum(slice) != u32::from_le_bytes(*crc) {
        return Err(Error::corrupt(
            name,
            usize_to_u64(body.len()),
            "checksum mismatch",
        ));
    }
    Ok(LeReader::new(name, body))
}

pub(super) fn decode_header(
    name: &str,
    header: &[u8],
    file_len: u64,
    ctx: IndexContext,
) -> Result<ParsedHeader, Error> {
    let home_bytes = ctx.home.to_bytes();
    let mut reader = checked_domain(name, header, &[TAG_HEADER, &home_bytes])?;
    reader.expect(INDEX_MAGIC, "not a WRSTPIX2 page index")?;
    let (slot_count, min_new_generation, free_count) =
        (reader.u64()?, reader.u64()?, reader.u64()?);
    let (root_count, roots_bytes_u32, children_bytes, index_id) =
        (reader.u32()?, reader.u32()?, reader.u64()?, reader.u64()?);
    reader.end()?;
    if index_id != ctx.index_id {
        return Err(Error::corrupt(name, 48, "WRSTPIX2 checkpoint id mismatch"));
    }
    if min_new_generation == 0 || free_count > slot_count {
        return Err(Error::corrupt(name, 8, "invalid WRSTPIX2 header counts"));
    }
    let roots_bytes = u64::from(roots_bytes_u32);
    if roots_bytes > usize_to_u64(MAX_ROOTS_BYTES) {
        return Err(Error::corrupt(name, 36, "roots section exceeds prefix cap"));
    }
    let min_roots = u64::from(root_count).saturating_mul(usize_to_u64(MIN_ROOT_RECORD_BYTES));
    if root_count > 0 && (roots_bytes == 0 || min_roots > roots_bytes) {
        return Err(Error::corrupt(name, 32, "inconsistent WRSTPIX2 root size"));
    }
    let entries_offset = usize_to_u64(HEADER_BYTES)
        .checked_add(roots_bytes)
        .ok_or_else(|| Error::corrupt(name, 32, "roots offset overflow"))?;
    let children_offset = entries_offset
        .checked_add(directory_bytes(slot_count)?)
        .ok_or_else(|| Error::corrupt(name, 8, "directory size overflow"))?;
    let expected_len = children_offset
        .checked_add(children_bytes)
        .ok_or_else(|| Error::corrupt(name, 40, "index length overflow"))?;
    if file_len != expected_len {
        return Err(Error::corrupt(name, 0, "WRSTPIX2 file length mismatch"));
    }
    Ok(ParsedHeader {
        slot_count,
        min_new_generation,
        free_count,
        root_count,
        roots_bytes,
        entries_offset,
        children_offset,
        children_bytes,
    })
}

pub(super) fn decode_roots(
    name: &str,
    slice: &[u8],
    ctx: IndexContext,
    hdr: &ParsedHeader,
) -> Result<(InlineRoots, Vec<(u64, u64)>), Error> {
    if slice.is_empty() {
        return Ok((BTreeMap::new(), Vec::new()));
    }
    let (home_bytes, idx_bytes) = (ctx.home.to_bytes(), ctx.index_id.to_le_bytes());
    let mut reader = checked_domain(name, slice, &[TAG_ROOTS, &home_bytes, &idx_bytes])?;
    let root_count_usize = u32_to_usize(hdr.root_count);
    let hdr_off = usize_to_u64(HEADER_BYTES);
    if root_count_usize
        .checked_mul(MIN_ROOT_RECORD_BYTES)
        .is_none_or(|need| need > reader.rest().len())
    {
        return Err(Error::corrupt(name, hdr_off, "root count exceeds section"));
    }
    let mut roots = BTreeMap::new();
    let mut total_inline_children = 0usize;
    for _ in 0..root_count_usize {
        let slot = reader.u64()?;
        let entry = decode_slot_entry(name, &mut reader, hdr.children_bytes)?;
        let inline_flag = reader.u8()?;
        if slot >= hdr.slot_count || !entry.live || roots.contains_key(&slot) {
            return Err(Error::corrupt(name, hdr_off, "invalid inline root entry"));
        }
        let inline_children = match inline_flag {
            0 => None,
            1 => {
                let count = u32_to_usize(entry.child_count);
                total_inline_children = total_inline_children.saturating_add(count);
                if count > MAX_INLINE_ROOT_CHILDREN
                    || total_inline_children > MAX_INLINE_ROOT_CHILDREN_TOTAL
                    || count
                        .checked_mul(16)
                        .is_none_or(|need| need > reader.rest().len())
                {
                    return Err(Error::corrupt(
                        name,
                        hdr_off,
                        "inline root children invalid",
                    ));
                }
                let mut children = Vec::with_capacity(count);
                for _ in 0..count {
                    children.push(PageRef::from_bytes(reader.array()?));
                }
                Some(children)
            }
            _ => return Err(Error::corrupt(name, hdr_off, "invalid inline root flag")),
        };
        roots.insert(slot, (entry, inline_children));
    }
    let hint_count = reader.count(16)?;
    if hint_count > MAX_INLINE_FREE_HINTS {
        return Err(Error::corrupt(name, hdr_off, "free hint count exceeds cap"));
    }
    let mut hints = Vec::with_capacity(hint_count);
    let mut seen_hints = BTreeSet::new();
    for _ in 0..hint_count {
        let slot = reader.u64()?;
        let generation = reader.u64()?;
        if slot >= hdr.slot_count
            || generation == u64::MAX
            || roots.contains_key(&slot)
            || !seen_hints.insert(slot)
        {
            return Err(Error::corrupt(name, hdr_off, "invalid free hint entry"));
        }
        hints.push((slot, generation));
    }
    reader.end()?;
    Ok((roots, hints))
}

pub(super) fn decode_block(
    name: &str,
    block_index: u64,
    raw: &[u8],
    count: usize,
    ctx: IndexContext,
    children_bytes: u64,
) -> Result<[DiskSlot; ENTRIES_PER_BLOCK], Error> {
    if raw.len() != block_wire_bytes(count) {
        return Err(Error::corrupt(name, 0, "directory block length mismatch"));
    }
    let (home_bytes, idx_bytes, block_id) = (
        ctx.home.to_bytes(),
        ctx.index_id.to_le_bytes(),
        block_index.to_le_bytes(),
    );
    let mut reader = checked_domain(name, raw, &[TAG_BLOCK, &home_bytes, &idx_bytes, &block_id])?;
    let mut entries = [DiskSlot::free(0); ENTRIES_PER_BLOCK];
    for slot in entries.iter_mut().take(count) {
        *slot = decode_slot_entry(name, &mut reader, children_bytes)?;
    }
    reader.end()?;
    Ok(entries)
}

pub(super) fn verify_children_raw(
    name: &str,
    (slot, generation): (u64, u64),
    raw: &[u8],
    child_count: u32,
    ctx: IndexContext,
) -> Result<(), Error> {
    if raw.len() != children_wire_bytes(name, child_count)? {
        return Err(Error::corrupt(name, 0, "children record length mismatch"));
    }
    let (h, id, s, g) = (
        ctx.home.to_bytes(),
        ctx.index_id.to_le_bytes(),
        slot.to_le_bytes(),
        generation.to_le_bytes(),
    );
    let _ = checked_domain(name, raw, &[TAG_CHILDREN, &h, &id, &s, &g])?;
    Ok(())
}

pub(super) fn decode_children(
    name: &str,
    (slot, generation): (u64, u64),
    raw: &[u8],
    child_count: u32,
    ctx: IndexContext,
) -> Result<Vec<PageRef>, Error> {
    if raw.len() != children_wire_bytes(name, child_count)? {
        return Err(Error::corrupt(name, 0, "children record length mismatch"));
    }
    let (h, id, s, g) = (
        ctx.home.to_bytes(),
        ctx.index_id.to_le_bytes(),
        slot.to_le_bytes(),
        generation.to_le_bytes(),
    );
    let mut reader = checked_domain(name, raw, &[TAG_CHILDREN, &h, &id, &s, &g])?;
    let count = u32_to_usize(child_count);
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        out.push(PageRef::from_bytes(reader.array()?));
    }
    reader.end()?;
    Ok(out)
}

pub(super) fn block_wire_bytes(entries: usize) -> usize {
    entries * SLOT_ENTRY_BYTES + BLOCK_CRC_BYTES
}

pub(super) fn children_wire_bytes(name: &str, child_count: u32) -> Result<usize, Error> {
    let count = u32_to_usize(child_count);
    if count > MAX_PAGE_CHILDREN {
        return Err(Error::corrupt(name, 0, "children count exceeds record cap"));
    }
    count
        .checked_mul(16)
        .and_then(|n| n.checked_add(4))
        .filter(|&len| len <= MAX_CHILDREN_RECORD_BYTES)
        .ok_or_else(|| Error::corrupt(name, 0, "children record size overflow"))
}

pub(super) fn write_slot_entry(writer: &mut LeWriter, entry: DiskSlot) {
    let len_and_state = if entry.live { LIVE_BIT | entry.len } else { 0 };
    writer
        .u64(entry.generation)
        .u32(len_and_state)
        .u32(if entry.live { entry.child_count } else { 0 })
        .u64(if entry.live && entry.child_count > 0 {
            entry.child_offset
        } else {
            0
        });
}

fn decode_slot_entry(
    name: &str,
    reader: &mut LeReader<'_>,
    children_bytes: u64,
) -> Result<DiskSlot, Error> {
    let (generation, len_and_state) = (reader.u64()?, reader.u32()?);
    let (child_count, child_offset) = (reader.u32()?, reader.u64()?);
    if len_and_state & LIVE_BIT == 0 {
        if len_and_state != 0 || child_count != 0 || child_offset != 0 {
            return Err(Error::corrupt(name, 0, "non-zero free slot metadata"));
        }
        return Ok(DiskSlot::free(generation));
    }
    let len = len_and_state & !LIVE_BIT;
    if u32_to_usize(len) > MAX_PAGE_BYTES {
        return Err(Error::corrupt(name, 0, "live page length exceeds slot"));
    }
    if child_count == 0 {
        if child_offset != 0 {
            return Err(Error::corrupt(name, 0, "non-zero empty child offset"));
        }
    } else {
        let need = usize_to_u64(children_wire_bytes(name, child_count)?);
        if child_offset
            .checked_add(need)
            .is_none_or(|end| end > children_bytes)
        {
            return Err(Error::corrupt(name, 0, "children range out of bounds"));
        }
    }
    Ok(DiskSlot::live(generation, len, child_count, child_offset))
}

pub(super) fn directory_bytes(slot_count: u64) -> Result<u64, Error> {
    let per_block = usize_to_u64(ENTRIES_PER_BLOCK);
    let full = (slot_count / per_block)
        .checked_mul(usize_to_u64(FULL_BLOCK_BYTES))
        .ok_or(Error::Exhausted)?;
    let rem = slot_count % per_block;
    let rem_bytes = if rem == 0 {
        0
    } else {
        rem * usize_to_u64(SLOT_ENTRY_BYTES) + usize_to_u64(BLOCK_CRC_BYTES)
    };
    full.checked_add(rem_bytes).ok_or(Error::Exhausted)
}
