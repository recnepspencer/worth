//! Inline-roots section and `(home, slot, generation)`-bound external
//! children codecs for `WRSTPIX3`.

use std::collections::{BTreeMap, BTreeSet};

use worth_id::{u32_to_usize, usize_to_u64, HomeId};

use super::{
    checked_domain, decode_slot_entry, write_slot_entry, IndexContext, InlineRoots, ParsedHeader,
    HEADER_BYTES, MAX_CHILDREN_RECORD_BYTES, MAX_INLINE_FREE_HINTS, MAX_INLINE_ROOT_CHILDREN,
    MAX_INLINE_ROOT_CHILDREN_TOTAL, MAX_ROOTS_BYTES, MIN_ROOT_RECORD_BYTES, TAG_CHILDREN,
    TAG_ROOTS,
};
use crate::crc32c::checksum;
use crate::little_endian::LeWriter;
use crate::pages::MAX_PAGE_CHILDREN;
use crate::{Error, PageRef};

pub(in crate::pages) fn encode_roots(
    ctx: IndexContext,
    roots: &InlineRoots,
    free_hints: &[(u64, u64)],
) -> Result<Vec<u8>, Error> {
    if roots.is_empty() && free_hints.is_empty() {
        return Ok(Vec::new());
    }
    let (home_bytes, idx_bytes) = (ctx.home.to_bytes(), ctx.index_id.to_le_bytes());
    let mut rbuf = LeWriter::default();
    for (&slot, (entry, inline_children)) in roots {
        rbuf.u64(slot);
        write_slot_entry(&mut rbuf, *entry);
        match inline_children {
            Some(children) => {
                rbuf.u8(1);
                for c in children {
                    rbuf.bytes(&c.to_bytes());
                }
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
    let encoded = rbuf.finish();
    if encoded.len() > MAX_ROOTS_BYTES {
        return Err(Error::Exhausted);
    }
    Ok(encoded)
}

pub(in crate::pages) fn decode_roots(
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

pub(in crate::pages) fn append_children_record(
    buf: &mut Vec<u8>,
    home: HomeId,
    (slot, generation): (u64, u64),
    children: &[PageRef],
) -> Result<u64, Error> {
    if children.len() > MAX_PAGE_CHILDREN {
        return Err(Error::Exhausted);
    }
    let start = buf.len();
    for c in children {
        buf.extend_from_slice(&c.to_bytes());
    }
    let body = buf.get(start..).unwrap_or_default();
    let crc = checksum(&[
        TAG_CHILDREN,
        &home.to_bytes(),
        &slot.to_le_bytes(),
        &generation.to_le_bytes(),
        body,
    ]);
    buf.extend_from_slice(&crc.to_le_bytes());
    Ok(usize_to_u64(start))
}

pub(in crate::pages) fn verify_children_raw(
    name: &str,
    home: HomeId,
    (slot, generation): (u64, u64),
    raw: &[u8],
    child_count: u32,
) -> Result<(), Error> {
    if raw.len() != children_wire_bytes(name, child_count)? {
        return Err(Error::corrupt(name, 0, "children record length mismatch"));
    }
    let (h, s, g) = (
        home.to_bytes(),
        slot.to_le_bytes(),
        generation.to_le_bytes(),
    );
    let _ = checked_domain(name, raw, &[TAG_CHILDREN, &h, &s, &g])?;
    Ok(())
}

pub(in crate::pages) fn decode_children(
    name: &str,
    home: HomeId,
    (slot, generation): (u64, u64),
    raw: &[u8],
    child_count: u32,
) -> Result<Vec<PageRef>, Error> {
    if raw.len() != children_wire_bytes(name, child_count)? {
        return Err(Error::corrupt(name, 0, "children record length mismatch"));
    }
    let (h, s, g) = (
        home.to_bytes(),
        slot.to_le_bytes(),
        generation.to_le_bytes(),
    );
    let mut reader = checked_domain(name, raw, &[TAG_CHILDREN, &h, &s, &g])?;
    let count = u32_to_usize(child_count);
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        out.push(PageRef::from_bytes(reader.array()?));
    }
    reader.end()?;
    Ok(out)
}

pub(in crate::pages) fn children_wire_bytes(name: &str, child_count: u32) -> Result<usize, Error> {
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
