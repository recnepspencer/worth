//! Page framing: every page a body is written to, the head, each overflow
//! chunk, and any intermediate link group, starts with a frame tag and the
//! page's S.5.1 security header. Ordinary small bodies fit in one `INLINE`
//! page; larger bodies spill to `CHUNK` pages behind a `CHUNKED` head; and
//! whenever chunks plus links exceed [`MAX_PAGE_CHILDREN`], a `CHUNKED_TREE`
//! head folds the flat reference list through bounded `LINK_GROUP` pages so
//! every written page stays within the store's child-reference cap.

use std::collections::BTreeMap;

use worth_id::{u32_to_usize, usize_to_u64};
use worth_store::{PageRef, PagedNodeStore, MAX_PAGE_BYTES, MAX_PAGE_CHILDREN};

use super::security::PageSecurity;
use crate::Error;

const INLINE: u8 = 0;
const CHUNKED: u8 = 1;
const CHUNK: u8 = 2;
const CHUNKED_TREE: u8 = 3;
const LINK_GROUP: u8 = 4;
const PACKED: u8 = 5;
/// Bound both compression scratch space and expansion of an untrusted frame.
const MAX_PACKED_BODY: usize = 16 * CHUNK_BYTES;

/// The body bytes one framed overflow chunk holds.
const CHUNK_BYTES: usize = MAX_PAGE_BYTES - 1 - PageSecurity::WIRE_BYTES;
/// Flat overflow heads carry the chunk count and a full prefix. Keep
/// link-tree heads separate: their bodies can be empty even with many links.
const PREFIX_BYTES: usize = CHUNK_BYTES - 4;
/// Bounded child fan-out for intermediate `LINK_GROUP` pages (`<= MAX_PAGE_CHILDREN`).
const GROUP_FANOUT: usize = 4096;
/// Maximum intermediate group levels (`4096^4` leaf links).
const MAX_TREE_DEPTH: usize = 4;
/// Hard ceiling on flattened references expanded from one `CHUNKED_TREE`
/// (above `DecodeBudget::STORED.bytes() / CHUNK_BYTES` = 1,054,757 chunks).
const MAX_TREE_LINKS: usize = 2 << 20;

/// How many pages deep a page graph may reach from the root a copy starts
/// at: far beyond any tree a checkpoint writes, so only a corrupt graph
/// reaches it, and a copy refuses it rather than exhaust its stack.
const MAX_PAGE_DEPTH: usize = 1024;

/// `body` framed under `tag` and the security header.
fn framed(tag: u8, body: &[u8]) -> Vec<u8> {
    let mut page = Vec::with_capacity(body.len() + 1 + PageSecurity::WIRE_BYTES);
    page.push(tag);
    PageSecurity::LOCAL.put(&mut page);
    page.extend_from_slice(body);
    page
}

/// The frame tag of `bytes` and what follows its security header,
/// refused unless the header is one this build opens.
fn unframed(bytes: &[u8]) -> Result<(u8, &[u8]), Error> {
    let Some((&tag, framed)) = bytes.split_first() else {
        return Err(Error::Corrupt("page frame tag"));
    };
    let (_, rest) = PageSecurity::take(framed)?;
    Ok((tag, rest))
}

/// A repeated posting key or settlement observation often pushes a node
/// just over one slot. Keep links separate so collection and transplant
/// follow exactly the same graph. Only accept a block if it fits inline.
pub(super) fn write_packed(
    pages: &super::Pages,
    body: &[u8],
    links: &[PageRef],
) -> Result<PageRef, Error> {
    if body.len() > CHUNK_BYTES && body.len() <= MAX_PACKED_BODY && links.len() <= MAX_PAGE_CHILDREN
    {
        let packed = lz4_flex::block::compress_prepend_size(body);
        if packed.len() <= CHUNK_BYTES {
            return pages.write_page(&framed(PACKED, &packed), links);
        }
    }
    write_body_on(pages, body, links)
}

fn unpack(block: &[u8]) -> Result<Vec<u8>, Error> {
    let corrupt = || Error::Corrupt("invalid packed page");
    let (size, data) = block.split_first_chunk::<4>().ok_or_else(corrupt)?;
    let len = u32_to_usize(u32::from_le_bytes(*size));
    if len <= CHUNK_BYTES || len > MAX_PACKED_BODY {
        return Err(corrupt());
    }
    let mut bytes = vec![0; len];
    if lz4_flex::block::decompress_into(data, &mut bytes).map_err(|_| corrupt())? != len {
        return Err(corrupt());
    }
    Ok(bytes)
}

/// Writes `body` with `links` and answers the page that holds it.
pub fn write_body(
    store: &PagedNodeStore,
    body: &[u8],
    links: &[PageRef],
) -> Result<PageRef, Error> {
    write_body_with(|bytes, refs| Ok(store.write(bytes, refs)?), body, links)
}

pub(super) fn write_body_on(
    pages: &super::Pages,
    body: &[u8],
    links: &[PageRef],
) -> Result<PageRef, Error> {
    write_body_with(|bytes, refs| pages.write_page(bytes, refs), body, links)
}

fn write_body_with(
    mut write: impl FnMut(&[u8], &[PageRef]) -> Result<PageRef, Error>,
    body: &[u8],
    links: &[PageRef],
) -> Result<PageRef, Error> {
    let limit = worth_value::DecodeBudget::STORED.bytes();
    if body.len() > limit {
        return Err(Error::Store(worth_store::Error::TooLarge {
            bytes: usize_to_u64(body.len()),
            limit: usize_to_u64(limit),
        }));
    }
    let chunk_count = if body.is_empty() {
        0
    } else {
        body.len().div_ceil(CHUNK_BYTES)
    };
    let total_links = chunk_count.checked_add(links.len());
    if total_links.is_none_or(|n| n > MAX_TREE_LINKS) {
        return Err(Error::Store(worth_store::Error::TooLarge {
            bytes: total_links
                .map(usize_to_u64)
                .unwrap_or(u64::MAX)
                .saturating_mul(16),
            limit: usize_to_u64(MAX_TREE_LINKS).saturating_mul(16),
        }));
    }
    if body.len() < MAX_PAGE_BYTES - PageSecurity::WIRE_BYTES && links.len() <= MAX_PAGE_CHILDREN {
        return write(&framed(INLINE, body), links);
    }
    let flat = body.len() > CHUNK_BYTES
        && (body.len() - PREFIX_BYTES).div_ceil(CHUNK_BYTES) + links.len() <= MAX_PAGE_CHILDREN;
    let (prefix, rest) = body.split_at(if flat { PREFIX_BYTES } else { 0 });
    let mut all = rest
        .chunks(CHUNK_BYTES)
        .map(|chunk| write(&framed(CHUNK, chunk), &[]))
        .collect::<Result<Vec<_>, _>>()?;
    let count = u32::try_from(all.len()).map_err(|_| Error::Corrupt("page chunk count"))?;
    all.extend_from_slice(links);
    if flat {
        let mut head = framed(CHUNKED, &count.to_le_bytes());
        head.extend_from_slice(prefix);
        return write(&head, &all);
    }
    let mut level = all;
    let mut depth: u8 = 0;
    while level.len() > MAX_PAGE_CHILDREN {
        depth = depth
            .checked_add(1)
            .filter(|&d| usize::from(d) <= MAX_TREE_DEPTH)
            .ok_or(Error::Corrupt("page link tree depth"))?;
        let mut next = Vec::with_capacity(level.len().div_ceil(GROUP_FANOUT));
        for group in level.chunks(GROUP_FANOUT) {
            next.push(write(&framed(LINK_GROUP, &[]), group)?);
        }
        level = next;
    }
    let [c0, c1, c2, c3] = count.to_le_bytes();
    let header = [c0, c1, c2, c3, depth];
    write(&framed(CHUNKED_TREE, &header), &level)
}

/// The body `page` holds and the links written with it.
pub fn read_body(store: &super::Pages, page: PageRef) -> Result<(Vec<u8>, Vec<PageRef>), Error> {
    let bytes = store.read(page)?;
    let mut links = store.children(page)?;
    match unframed(&bytes)? {
        (PACKED, block) => Ok((unpack(block)?, links)),
        (INLINE, body) => Ok((body.to_vec(), links)),
        (CHUNKED, header) => {
            let (count, prefix) = header
                .split_first_chunk::<4>()
                .ok_or(Error::Corrupt("page chunk header"))?;
            let count = u32_to_usize(u32::from_le_bytes(*count));
            let limit = worth_value::DecodeBudget::STORED.bytes();
            if prefix.len() != PREFIX_BYTES
                || count == 0
                || count > links.len()
                || count > limit.div_ceil(CHUNK_BYTES)
            {
                return Err(Error::Corrupt("page chunk count"));
            }
            let body = read_chunks(store, &mut links, count, limit, prefix)?;
            if body.len() <= CHUNK_BYTES {
                return Err(Error::Corrupt("short overflow body"));
            }
            Ok((body, links))
        }
        (CHUNKED_TREE, header) => {
            let [c0, c1, c2, c3, depth_byte]: [u8; 5] = header
                .try_into()
                .map_err(|_| Error::Corrupt("page chunk header"))?;
            let count = u32_to_usize(u32::from_le_bytes([c0, c1, c2, c3]));
            let depth = usize::from(depth_byte);
            let limit = worth_value::DecodeBudget::STORED.bytes();
            if depth == 0 || depth > MAX_TREE_DEPTH || count > limit.div_ceil(CHUNK_BYTES) {
                return Err(Error::Corrupt("page link tree header"));
            }
            links = expand_link_tree(store, links, depth)?;
            if links.len() <= MAX_PAGE_CHILDREN || count > links.len() {
                return Err(Error::Corrupt("page link tree count"));
            }
            let body = if count == 0 {
                Vec::new()
            } else {
                read_chunks(store, &mut links, count, limit, &[])?
            };
            Ok((body, links))
        }
        (_, _) => Err(Error::Corrupt("page frame tag")),
    }
}

fn expand_link_tree(
    store: &super::Pages,
    mut level: Vec<PageRef>,
    depth: usize,
) -> Result<Vec<PageRef>, Error> {
    if level.is_empty() {
        return Err(Error::Corrupt("empty page link tree"));
    }
    for _ in 0..depth {
        let mut next = Vec::new();
        for group in level {
            let bytes = store.read(group)?;
            match unframed(&bytes)? {
                (LINK_GROUP, []) => {}
                (_, _) => return Err(Error::Corrupt("page group frame tag")),
            }
            let children = store.children(group)?;
            if children.is_empty()
                || children.len() > MAX_PAGE_CHILDREN
                || next.len().saturating_add(children.len()) > MAX_TREE_LINKS
            {
                return Err(Error::Corrupt("page group links"));
            }
            next.extend(children);
        }
        level = next;
    }
    Ok(level)
}

fn read_chunks(
    store: &super::Pages,
    links: &mut Vec<PageRef>,
    count: usize,
    limit: usize,
    prefix: &[u8],
) -> Result<Vec<u8>, Error> {
    let mut body = prefix.to_vec();
    for (position, chunk) in links.drain(..count).enumerate() {
        match unframed(&store.read(chunk)?)? {
            (CHUNK, part)
                if !part.is_empty()
                    && part.len() <= CHUNK_BYTES
                    && body.len() + part.len() <= limit
                    && (position + 1 == count || part.len() == CHUNK_BYTES) =>
            {
                if store.inspecting() && !store.children(chunk)?.is_empty() {
                    return Err(Error::Corrupt("unexpected page chunk links"));
                }
                body.extend_from_slice(part);
            }
            (_, _) => return Err(Error::Corrupt("page chunk frame tag")),
        }
    }
    Ok(body)
}

/// Copies `root` and every page it reaches from `from` into `to`, page by
/// page with remapped links, without decoding a body. Pages reached twice
/// are copied once; a graph deeper than [`MAX_PAGE_DEPTH`] is refused as
/// corrupt.
pub fn transplant<T: Copy>(
    from: &PagedNodeStore,
    root: PageRef,
    copied: &mut BTreeMap<PageRef, T>,
    mut write: impl FnMut(&[u8], &[T]) -> Result<T, Error>,
) -> Result<T, Error> {
    let mut work = vec![(root, 1, false)];
    while let Some((page, depth, returning)) = work.pop() {
        if copied.contains_key(&page) {
            continue;
        }
        if depth > MAX_PAGE_DEPTH {
            return Err(Error::Corrupt(
                "a page graph nests deeper than any checkpoint writes",
            ));
        }
        let children = from.children(page)?;
        if returning {
            let links = child_links(&children, copied)?;
            copied.insert(page, write(&from.read(page)?, &links)?);
        } else {
            work.push((page, depth, true));
            work.extend(children.into_iter().map(|child| (child, depth + 1, false)));
        }
    }
    copied
        .get(&root)
        .copied()
        .ok_or(Error::Corrupt("missing root"))
}

fn child_links<T: Copy>(
    children: &[PageRef],
    copied: &BTreeMap<PageRef, T>,
) -> Result<Vec<T>, Error> {
    children
        .iter()
        .map(|child| {
            copied
                .get(child)
                .copied()
                .ok_or(Error::Corrupt("missing child"))
        })
        .collect::<Result<Vec<_>, _>>()
}
