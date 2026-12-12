//! Page framing: every page a body is written to, the head and each of its
//! overflow chunks alike, starts with a frame tag and the page's S.5.1
//! security header. Then comes one encoded body; or, on a head page over
//! overflow chunks, the chunk count, with the body's store links after the
//! chunks in the head's link list; or, on a chunk, its share of the body.

use std::collections::BTreeMap;

use worth_id::u32_to_usize;
use worth_store::{PageRef, PagedNodeStore, MAX_PAGE_BYTES};

use super::security::PageSecurity;
use crate::Error;

const INLINE: u8 = 0;
const CHUNKED: u8 = 1;
const CHUNK: u8 = 2;

/// The body bytes one framed overflow chunk holds.
const CHUNK_BYTES: usize = MAX_PAGE_BYTES - 1 - PageSecurity::WIRE_BYTES;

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

/// Writes `body` with `links` and answers the page that holds it.
pub(crate) fn write_body(
    store: &PagedNodeStore,
    body: &[u8],
    links: &[PageRef],
) -> Result<PageRef, Error> {
    framed_body(|bytes, links| store.write(bytes, links), body, links)
}
pub(super) fn framed_body(
    write: impl Fn(&[u8], &[PageRef]) -> Result<PageRef, worth_store::Error>,
    body: &[u8],
    links: &[PageRef],
) -> Result<PageRef, Error> {
    if body.len() < MAX_PAGE_BYTES - PageSecurity::WIRE_BYTES {
        return Ok(write(&framed(INLINE, body), links)?);
    }
    let chunks = body
        .chunks(CHUNK_BYTES)
        .map(|chunk| write(&framed(CHUNK, chunk), &[]))
        .collect::<Result<Vec<_>, _>>()?;
    let count = u32::try_from(chunks.len()).map_err(|_| Error::Corrupt("page chunk count"))?;
    let mut all = chunks;
    all.extend_from_slice(links);
    Ok(write(&framed(CHUNKED, &count.to_le_bytes()), &all)?)
}

/// The body `page` holds and the links written with it.
pub(crate) fn read_body(
    store: &super::Pages,
    page: PageRef,
) -> Result<(Vec<u8>, Vec<PageRef>), Error> {
    let bytes = store.read(page)?;
    let mut links = store.children(page)?;
    match unframed(&bytes)? {
        (INLINE, body) => Ok((body.to_vec(), links)),
        (CHUNKED, count) => {
            let count: [u8; 4] = count
                .try_into()
                .map_err(|_| Error::Corrupt("page chunk header"))?;
            let count = u32_to_usize(u32::from_le_bytes(count));
            let limit = worth_value::DecodeBudget::STORED.bytes();
            if count < 2 || count > links.len() || count > limit.div_ceil(CHUNK_BYTES) {
                return Err(Error::Corrupt("page chunk count"));
            }
            let mut body = Vec::new();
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
                        body.extend_from_slice(part)
                    }
                    (_, _) => return Err(Error::Corrupt("page chunk frame tag")),
                }
            }
            Ok((body, links))
        }
        (_, _) => Err(Error::Corrupt("page frame tag")),
    }
}

/// Copies `root` and every page it reaches from `from` into `to`, page by
/// page with remapped links, without decoding a body. Pages reached twice
/// are copied once; a graph deeper than [`MAX_PAGE_DEPTH`] is refused as
/// corrupt.
pub(crate) fn transplant<T: Copy>(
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
            let links = children
                .iter()
                .map(|child| {
                    copied
                        .get(child)
                        .copied()
                        .ok_or(Error::Corrupt("missing child"))
                })
                .collect::<Result<Vec<_>, _>>()?;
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

impl super::Pages {
    pub(crate) fn flush_replica(
        &self,
        permit: worth_store::ReplicaPages,
        flush: impl FnOnce() -> Result<PageRef, Error>,
    ) -> Result<PageRef, Error> {
        *self.shared.replica.lock().map_err(|_| Error::Poisoned)? = Some(permit);
        let result = flush();
        *self.shared.replica.lock().map_err(|_| Error::Poisoned)? = None;
        result
    }
    pub(crate) fn persist(&self, bytes: &[u8], links: &[PageRef]) -> Result<PageRef, Error> {
        if let Ok(store) = self.writer() {
            return write_body(store, bytes, links);
        }
        let guard = self.shared.replica.lock().map_err(|_| Error::Poisoned)?;
        let permit = guard
            .as_ref()
            .ok_or(Error::Schema("cannot persist during recovery"))?;
        framed_body(|bytes, links| permit.write(bytes, links), bytes, links)
    }
}
