//! Page framing: a frame tag and the page's S.5.1 security header, then
//! one encoded body, or, on a head page over overflow chunks, the chunk
//! count, with the body's store links after the chunks in the head's link
//! list.

use std::collections::BTreeMap;

use worth_id::u32_to_usize;
use worth_store::{PageRef, PagedNodeStore, MAX_PAGE_BYTES};

use super::security::PageSecurity;
use crate::Error;

const INLINE: u8 = 0;
const CHUNKED: u8 = 1;

/// Writes `body` with `links` and answers the page that holds it.
pub(crate) fn write_body(
    store: &PagedNodeStore,
    body: &[u8],
    links: &[PageRef],
) -> Result<PageRef, Error> {
    if body.len() < MAX_PAGE_BYTES - PageSecurity::WIRE_BYTES {
        let mut page = Vec::with_capacity(body.len() + 1 + PageSecurity::WIRE_BYTES);
        page.push(INLINE);
        PageSecurity::LOCAL.put(&mut page);
        page.extend_from_slice(body);
        return Ok(store.write(&page, links)?);
    }
    let chunks = body
        .chunks(MAX_PAGE_BYTES)
        .map(|chunk| store.write(chunk, &[]))
        .collect::<Result<Vec<_>, _>>()?;
    let count = u32::try_from(chunks.len()).map_err(|_| Error::Corrupt("page chunk count"))?;
    let mut head = vec![CHUNKED];
    PageSecurity::LOCAL.put(&mut head);
    head.extend_from_slice(&count.to_le_bytes());
    let mut all = chunks;
    all.extend_from_slice(links);
    Ok(store.write(&head, &all)?)
}

/// The body `page` holds and the links written with it.
pub(crate) fn read_body(
    store: &PagedNodeStore,
    page: PageRef,
) -> Result<(Vec<u8>, Vec<PageRef>), Error> {
    let bytes = store.read(page)?;
    let mut links = store.children(page)?;
    let Some((&tag, framed)) = bytes.split_first() else {
        return Err(Error::Corrupt("page frame tag"));
    };
    let (_, rest) = PageSecurity::take(framed)?;
    match (tag, rest) {
        (INLINE, body) => Ok((body.to_vec(), links)),
        (CHUNKED, count) => {
            let count: [u8; 4] = count
                .try_into()
                .map_err(|_| Error::Corrupt("page chunk header"))?;
            let count = u32_to_usize(u32::from_le_bytes(count));
            if count == 0 || count > links.len() {
                return Err(Error::Corrupt("page chunk count"));
            }
            let mut body = Vec::with_capacity(count * MAX_PAGE_BYTES);
            for chunk in links.drain(..count) {
                body.extend_from_slice(&store.read(chunk)?);
            }
            Ok((body, links))
        }
        (_, _) => Err(Error::Corrupt("page frame tag")),
    }
}

/// Copies `root` and every page it reaches from `from` into `to`, page by
/// page with remapped links, without decoding a body. Pages reached twice
/// are copied once.
pub(crate) fn transplant(
    from: &PagedNodeStore,
    to: &PagedNodeStore,
    root: PageRef,
    copied: &mut BTreeMap<PageRef, PageRef>,
) -> Result<PageRef, Error> {
    if let Some(page) = copied.get(&root) {
        return Ok(*page);
    }
    let mut links = Vec::new();
    for link in from.children(root)? {
        links.push(transplant(from, to, link, copied)?);
    }
    let page = to.write(&from.read(root)?, &links)?;
    copied.insert(root, page);
    Ok(page)
}
