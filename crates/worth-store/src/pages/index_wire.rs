//! Wire layout and authenticated header/slot codecs for `WRSTPIX3`: a
//! strictly `<= 4 KiB` index root referencing copy-on-write 4 KiB index blocks
//! (`WIBL` leaf / `WIBI` internal) and `(home, slot, generation)`-bound children.

mod blocks;
mod sections;

use std::collections::BTreeMap;

use worth_id::{u32_to_usize, usize_to_u64, HomeId};

use super::{MAX_PAGE_BYTES, MAX_PAGE_CHILDREN};
use crate::crc32c::checksum;
use crate::little_endian::{LeReader, LeWriter};
use crate::{Error, PageRef};

pub(super) use blocks::{
    decode_internal_block, decode_leaf_block, encode_internal_block, encode_leaf_block,
};
pub(super) use sections::{
    append_children_record, children_wire_bytes, decode_children, decode_roots, encode_roots,
    verify_children_raw,
};

pub(super) const INDEX_MAGIC: &[u8; 8] = b"WRSTPIX3";
const LEAF_MAGIC: &[u8; 4] = b"WIBL";
const INTERNAL_MAGIC: &[u8; 4] = b"WIBI";
const TAG_HEADER: &[u8; 8] = b"WPIX3H\0\0";
const TAG_ROOTS: &[u8; 8] = b"WPIX3R\0\0";
const TAG_LEAF: &[u8; 8] = b"WPIX3L\0\0";
const TAG_INTERNAL: &[u8; 8] = b"WPIX3I\0\0";
const TAG_CHILDREN: &[u8; 8] = b"WPIX3C\0\0";

pub(super) const HEADER_BYTES: usize = 96;
pub(super) const MAX_PREFIX_BYTES: usize = 4096;
pub(super) const MAX_ROOTS_BYTES: usize = MAX_PREFIX_BYTES - HEADER_BYTES;
pub(super) const SLOT_ENTRY_BYTES: usize = 24;
pub(super) const SLOTS_PER_LEAF: usize = 128;
pub(super) const INTERNAL_FANOUT: usize = 128;
pub(super) const MAX_TREE_HEIGHT: u32 = 8;
pub(super) const MAX_INLINE_FREE_HINTS: usize = 64;
pub(super) const MAX_INLINE_ROOT_CHILDREN: usize = 16;
pub(super) const MAX_INLINE_ROOT_CHILDREN_TOTAL: usize = 128;
pub(super) const MAX_CHILDREN_RECORD_BYTES: usize = MAX_PAGE_CHILDREN * 16 + 4;
pub(super) const MIN_ROOT_RECORD_BYTES: usize = 8 + SLOT_ENTRY_BYTES + 1;
const LIVE_BIT: u32 = 1 << 31;

/// Durable identity of one published page index root.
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

/// Pointer from a parent CoW block (or root) to a child 4 KiB CoW block.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct BlockPtr {
    pub(super) block_id: u64,
    pub(super) written_gen: u64,
}

impl BlockPtr {
    pub(super) const EMPTY: Self = Self {
        block_id: u64::MAX,
        written_gen: 0,
    };

    pub(super) fn is_empty(self) -> bool {
        self.block_id == u64::MAX
    }
}

/// Decoded 4 KiB internal CoW index block.
#[derive(Clone)]
pub(super) struct InternalBlock {
    pub(super) level: u16,
    pub(super) child_count: u16,
    pub(super) first_group: u64,
    pub(super) children: [BlockPtr; INTERNAL_FANOUT],
}

/// Manifest root directory metadata plus optional bounded inline children.
pub(super) type InlineRoots = BTreeMap<u64, (DiskSlot, Option<Vec<PageRef>>)>;

#[derive(Clone, Copy, Debug)]
pub(super) struct ParsedHeader {
    pub(super) slot_count: u64,
    pub(super) min_new_generation: u64,
    pub(super) free_count: u64,
    pub(super) root_count: u32,
    pub(super) roots_bytes: u64,
    pub(super) children_bytes: u64,
    pub(super) arena: u64,
    pub(super) root_ptr: BlockPtr,
    pub(super) next_block_id: u64,
    pub(super) tree_height: u32,
}

pub(super) fn peek_arena(header: &[u8]) -> Option<u64> {
    if header.len() < HEADER_BYTES || header.get(..8) != Some(INDEX_MAGIC.as_slice()) {
        return None;
    }
    let bytes: [u8; 8] = header.get(56..64)?.try_into().ok()?;
    Some(u64::from_le_bytes(bytes))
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

pub(super) fn encode_header(ctx: IndexContext, hdr: &ParsedHeader) -> Vec<u8> {
    let mut writer = LeWriter::with_capacity(HEADER_BYTES);
    let roots_bytes = u32::try_from(hdr.roots_bytes).unwrap_or(0);
    writer
        .bytes(INDEX_MAGIC)
        .u64(hdr.slot_count)
        .u64(hdr.min_new_generation)
        .u64(hdr.free_count)
        .u32(hdr.root_count)
        .u32(roots_bytes)
        .u64(hdr.children_bytes)
        .u64(ctx.index_id)
        .u64(hdr.arena)
        .u64(hdr.root_ptr.block_id)
        .u64(hdr.root_ptr.written_gen)
        .u64(hdr.next_block_id)
        .u32(hdr.tree_height);
    let home_bytes = ctx.home.to_bytes();
    let header_crc = checksum(&[TAG_HEADER, &home_bytes, writer.as_bytes()]);
    writer.u32(header_crc);
    writer.finish()
}

pub(super) fn decode_header(
    name: &str,
    prefix: &[u8],
    file_len: u64,
    ctx: IndexContext,
) -> Result<ParsedHeader, Error> {
    let home_bytes = ctx.home.to_bytes();
    // A complete empty PIX2 index is just its 60-byte header.
    let header = prefix.get(..HEADER_BYTES).unwrap_or(prefix);
    if header.len() >= 60 {
        crate::little_endian::check_version(name, header, INDEX_MAGIC, [TAG_HEADER, &home_bytes])?;
    }
    if header.len() < HEADER_BYTES {
        return Err(Error::corrupt(name, 0, "truncated WRSTPIX3 header"));
    }
    let mut reader = checked_domain(name, header, &[TAG_HEADER, &home_bytes])?;
    reader.expect(INDEX_MAGIC, "not a WRSTPIX3 page index")?;
    let (slot_count, min_new_generation, free_count) =
        (reader.u64()?, reader.u64()?, reader.u64()?);
    let (root_count, roots_bytes_u32, children_bytes, index_id) =
        (reader.u32()?, reader.u32()?, reader.u64()?, reader.u64()?);
    let (arena, root_block_id, root_block_gen, next_block_id, tree_height) = (
        reader.u64()?,
        reader.u64()?,
        reader.u64()?,
        reader.u64()?,
        reader.u32()?,
    );
    reader.end()?;
    if index_id != ctx.index_id {
        return Err(Error::corrupt(name, 48, "WRSTPIX3 checkpoint id mismatch"));
    }
    if min_new_generation == 0 || free_count > slot_count || tree_height > MAX_TREE_HEIGHT {
        return Err(Error::corrupt(name, 8, "invalid WRSTPIX3 header counts"));
    }
    let root_ptr = BlockPtr {
        block_id: root_block_id,
        written_gen: root_block_gen,
    };
    if slot_count == 0 {
        if tree_height != 0 || !root_ptr.is_empty() {
            return Err(Error::corrupt(name, 64, "non-empty tree for zero slots"));
        }
    } else if tree_height == 0 || root_ptr.is_empty() || root_ptr.block_id >= next_block_id {
        return Err(Error::corrupt(name, 64, "invalid CoW root block pointer"));
    }
    let roots_bytes = u64::from(roots_bytes_u32);
    if roots_bytes > usize_to_u64(MAX_ROOTS_BYTES) {
        return Err(Error::corrupt(name, 36, "roots section exceeds prefix cap"));
    }
    let min_roots = u64::from(root_count).saturating_mul(usize_to_u64(MIN_ROOT_RECORD_BYTES));
    if root_count > 0 && (roots_bytes == 0 || min_roots > roots_bytes) {
        return Err(Error::corrupt(name, 32, "inconsistent WRSTPIX3 root size"));
    }
    let expected_len = usize_to_u64(HEADER_BYTES)
        .checked_add(roots_bytes)
        .ok_or_else(|| Error::corrupt(name, 36, "roots length overflow"))?;
    if file_len != expected_len {
        return Err(Error::corrupt(name, 0, "WRSTPIX3 file length mismatch"));
    }
    Ok(ParsedHeader {
        slot_count,
        min_new_generation,
        free_count,
        root_count,
        roots_bytes,
        children_bytes,
        arena,
        root_ptr,
        next_block_id,
        tree_height,
    })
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
