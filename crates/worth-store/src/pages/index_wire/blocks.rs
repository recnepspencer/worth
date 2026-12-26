//! 4 KiB copy-on-write index block codecs (`WIBL` leaf and `WIBI` internal).

use worth_id::{u32_to_usize, HomeId};

use super::{
    checked_domain, decode_slot_entry, write_slot_entry, BlockPtr, DiskSlot, InternalBlock,
    INTERNAL_FANOUT, INTERNAL_MAGIC, LEAF_MAGIC, SLOTS_PER_LEAF, TAG_INTERNAL, TAG_LEAF,
};
use crate::crc32c::checksum;
use crate::little_endian::LeWriter;
use crate::pages::INDEX_BLOCK_BYTES;
use crate::Error;

const BLOCK_CRC_OFFSET: usize = INDEX_BLOCK_BYTES - 4;

pub(in crate::pages) fn encode_leaf_block(
    home: HomeId,
    ptr: BlockPtr,
    slot_group: u64,
    entry_count: usize,
    entries: &[DiskSlot; SLOTS_PER_LEAF],
) -> Vec<u8> {
    let mut out = LeWriter::with_capacity(INDEX_BLOCK_BYTES);
    let count_u32 = u32::try_from(entry_count.min(SLOTS_PER_LEAF)).unwrap_or(0);
    out.bytes(LEAF_MAGIC)
        .u32(count_u32)
        .u64(ptr.block_id)
        .u64(slot_group)
        .u64(ptr.written_gen);
    for &entry in entries.iter().take(SLOTS_PER_LEAF) {
        write_slot_entry(&mut out, entry);
    }
    let mut raw = out.finish();
    raw.resize(BLOCK_CRC_OFFSET, 0);
    let crc = checksum(&[
        TAG_LEAF,
        &home.to_bytes(),
        &ptr.block_id.to_le_bytes(),
        &slot_group.to_le_bytes(),
        &ptr.written_gen.to_le_bytes(),
        &raw,
    ]);
    raw.extend_from_slice(&crc.to_le_bytes());
    raw
}

pub(in crate::pages) fn decode_leaf_block(
    name: &str,
    home: HomeId,
    expected: BlockPtr,
    expected_group: u64,
    raw: &[u8],
    children_bytes: u64,
) -> Result<[DiskSlot; SLOTS_PER_LEAF], Error> {
    if raw.len() != INDEX_BLOCK_BYTES {
        return Err(Error::corrupt(name, 0, "leaf index block length mismatch"));
    }
    let (h, bid, grp, wgen) = (
        home.to_bytes(),
        expected.block_id.to_le_bytes(),
        expected_group.to_le_bytes(),
        expected.written_gen.to_le_bytes(),
    );
    let mut reader = checked_domain(name, raw, &[TAG_LEAF, &h, &bid, &grp, &wgen])?;
    reader.expect(LEAF_MAGIC, "not a WIBL index leaf block")?;
    let entry_count = u32_to_usize(reader.u32()?);
    let (block_id, slot_group, written_gen) = (reader.u64()?, reader.u64()?, reader.u64()?);
    if entry_count == 0
        || entry_count > SLOTS_PER_LEAF
        || block_id != expected.block_id
        || slot_group != expected_group
        || written_gen != expected.written_gen
    {
        return Err(Error::corrupt(
            name,
            0,
            "leaf index block identity mismatch",
        ));
    }
    let mut entries = [DiskSlot::free(0); SLOTS_PER_LEAF];
    for slot in entries.iter_mut().take(entry_count) {
        *slot = decode_slot_entry(name, &mut reader, children_bytes)?;
    }
    Ok(entries)
}

pub(in crate::pages) fn encode_internal_block(
    home: HomeId,
    ptr: BlockPtr,
    block: &InternalBlock,
) -> Vec<u8> {
    let mut out = LeWriter::with_capacity(INDEX_BLOCK_BYTES);
    out.bytes(INTERNAL_MAGIC)
        .bytes(&block.level.to_le_bytes())
        .bytes(&block.child_count.to_le_bytes())
        .u64(ptr.block_id)
        .u64(block.first_group)
        .u64(ptr.written_gen);
    for child in &block.children {
        out.u64(child.block_id).u64(child.written_gen);
    }
    let mut raw = out.finish();
    raw.resize(BLOCK_CRC_OFFSET, 0);
    let crc = checksum(&[
        TAG_INTERNAL,
        &home.to_bytes(),
        &ptr.block_id.to_le_bytes(),
        &block.first_group.to_le_bytes(),
        &ptr.written_gen.to_le_bytes(),
        &raw,
    ]);
    raw.extend_from_slice(&crc.to_le_bytes());
    raw
}

pub(in crate::pages) fn decode_internal_block(
    name: &str,
    home: HomeId,
    expected: BlockPtr,
    expected_level: u16,
    expected_first_group: u64,
    next_block_id: u64,
    raw: &[u8],
) -> Result<InternalBlock, Error> {
    if raw.len() != INDEX_BLOCK_BYTES {
        return Err(Error::corrupt(name, 0, "internal block length mismatch"));
    }
    let (h, bid, fg, wgen) = (
        home.to_bytes(),
        expected.block_id.to_le_bytes(),
        expected_first_group.to_le_bytes(),
        expected.written_gen.to_le_bytes(),
    );
    let mut reader = checked_domain(name, raw, &[TAG_INTERNAL, &h, &bid, &fg, &wgen])?;
    reader.expect(INTERNAL_MAGIC, "not a WIBI internal block")?;
    let level = u16::from_le_bytes(reader.array()?);
    let child_count = u16::from_le_bytes(reader.array()?);
    let (block_id, first_group, written_gen) = (reader.u64()?, reader.u64()?, reader.u64()?);
    let count = usize::from(child_count);
    if level != expected_level
        || count == 0
        || count > INTERNAL_FANOUT
        || block_id != expected.block_id
        || first_group != expected_first_group
        || written_gen != expected.written_gen
    {
        return Err(Error::corrupt(name, 0, "internal block identity mismatch"));
    }
    let mut children = [BlockPtr::EMPTY; INTERNAL_FANOUT];
    for (idx, dst) in children.iter_mut().enumerate() {
        let ptr = BlockPtr {
            block_id: reader.u64()?,
            written_gen: reader.u64()?,
        };
        if idx < count && (ptr.is_empty() || ptr.block_id >= next_block_id) {
            return Err(Error::corrupt(name, 0, "invalid child block pointer"));
        }
        *dst = ptr;
    }
    Ok(InternalBlock {
        level,
        child_count,
        first_group,
        children,
    })
}
