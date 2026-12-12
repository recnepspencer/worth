//! The initial imported root has no local WAL frames. Commit its contents
//! and graph edges while transplanting, before this Home issues any stamp.
use super::{flush, write_body, DbRoot, Declarations, Error, PageRef, Store};
use crate::pages::transplant;
use std::collections::BTreeMap;
use worth_id::{usize_to_u64, Derivation, Domain};

fn link_page(previous: [u8; 32], body: &[u8], links: &[PageRef]) -> [u8; 32] {
    let mut hash = Derivation::new(Domain::RecoveryBase)
        .framed(b"seed page")
        .fixed(&previous)
        .framed(body)
        .u64(usize_to_u64(links.len()));
    for child in links {
        hash = hash.fixed(&child.to_bytes());
    }
    hash.finish()
}

/// Seeds a fresh store above the selected log floor. The root is flushed into
/// its own store and every page it reaches is copied across.
/// The caller keeps `root`'s home from checkpointing (see
/// [`super::Home::with_pages_kept`]), so no page is reclaimed while it is copied.
pub(in crate::home) fn seed(
    store: Store,
    isolation: Option<[u8; 32]>,
    (root, clock): (&DbRoot, i64),
    blobs: &worth_store::BlobStore,
    declarations: Declarations,
) -> Result<(Store, PageRef), Error> {
    crate::home::blob_gc::seed_blobs(root, blobs, store.blobs())?;
    let (body, links) = flush(root, clock, declarations, isolation)?;
    let mut digest = [0; 32];
    let mut copied = BTreeMap::new();
    let source = root.pages.writer()?;
    let links = links
        .into_iter()
        .map(|link| {
            transplant(source, link, &mut copied, |body, links| {
                digest = link_page(digest, body, links);
                Ok(store.pages().write(body, links)?)
            })
        })
        .collect::<Result<Vec<_>, Error>>()?;
    let top = write_body(store.pages(), &body, &links)?;
    let store = store.seed_checkpoint(top, link_page(digest, &body, &links))?;
    Ok((store, top))
}
