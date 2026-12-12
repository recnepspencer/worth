//! Replace a planted record and reseal its page chain so the row decoder
//! sees the malformed value behind valid storage checksums.
use worth_id::HomeId;
use worth_store::{PageRef, PagedNodeStore, RamDisk, RamMedia, Store, StoreConfig};

/// Rewrites every page under `page` holding `from` to hold `to` instead,
/// counting the places rewritten.
fn forge(pages: &PagedNodeStore, page: PageRef, (from, to): (&[u8], &[u8])) -> (PageRef, usize) {
    let mut bytes = pages.read(page).unwrap().to_vec();
    let (mut children, mut found) = (Vec::new(), 0);
    for child in pages.children(page).unwrap() {
        let (child, below) = forge(pages, child, (from, to));
        children.push(child);
        found += below;
    }
    while let Some(at) = bytes.windows(from.len()).position(|w| w == from) {
        bytes[at..at + from.len()].copy_from_slice(to);
        found += 1;
    }
    match found {
        0 => (page, 0),
        _ => (pages.write(&bytes, &children).unwrap(), found),
    }
}

pub(crate) fn corrupt_record_hits(disk: &RamDisk, from: &[u8], to: &[u8], expected: usize) {
    assert_eq!(from.len(), to.len());
    let config = StoreConfig::new(HomeId::from_bytes([9; 16]));
    let (store, recovery) = Store::open(RamMedia::new(disk), config).unwrap();
    let mut roots = recovery.roots().to_vec();
    let mut found = 0;
    for root in &mut roots {
        let (forged, at) = forge(store.pages(), *root, (from, to));
        (*root, found) = (forged, found + at);
    }
    assert_eq!(found, expected, "the planted record count matches");
    store.checkpoint(&roots, store.last_lsn()).unwrap();
}

pub(crate) fn corrupt_record(disk: &RamDisk, from: &[u8], to: &[u8]) {
    corrupt_record_hits(disk, from, to, 1);
}
