//! Gate 3: a cold reopen behind 100 checkpoints reads a fixed number of
//! metadata artifacts (manifest, live WAL, page index) before the first page
//! read, whether the store holds 1x or 10x the pages, on RAM and on a real
//! file system.

use store_perf_court::{MediaTally, TalliedMedia};
use worth_store::{Durability, FsMedia, Media, PageRef, RamDisk, RamMedia, Store};

use crate::{config, scratch_dir};

const CHECKPOINTS: usize = 100;

/// Builds a store of `CHECKPOINTS` rounds, each adding `leaves` pages under
/// a root that links the previous root, so every page stays live.
fn build(media: impl Media + 'static, leaves: usize) {
    let (store, _) = Store::open(media, config()).unwrap();
    let mut root: Option<PageRef> = None;
    for round in 0..CHECKPOINTS {
        let mut links: Vec<PageRef> = (0..leaves)
            .map(|leaf| {
                store
                    .pages()
                    .write(&[(round + leaf) as u8; 2048], &[])
                    .unwrap()
            })
            .collect();
        links.extend(root);
        let next = store
            .pages()
            .write(&(round as u64).to_le_bytes(), &links)
            .unwrap();
        drop(
            store
                .commit(b"round", Durability::StrictFullSync, ())
                .unwrap(),
        );
        store.checkpoint(&[next], store.last_lsn()).unwrap();
        root = Some(next);
    }
}

/// What a cold open read before the first page read, and what that first
/// page read added.
fn reopen(media: impl Media + 'static) -> (MediaTally, MediaTally) {
    let media = TalliedMedia::new(media);
    let tally = media.tally();
    let (store, recovery) = Store::open(media, config()).unwrap();
    let opened = tally();
    let root = recovery.roots()[0];
    store.pages().read(root).unwrap();
    (opened.clone(), tally().since(&opened))
}

/// The gate itself, over the reopens of a 1x and a 10x store.
fn assert_flat(small: (MediaTally, MediaTally), large: (MediaTally, MediaTally)) {
    let ((small, small_page), (large, large_page)) = (small, large);
    assert_eq!(
        small, large,
        "a reopen of 10x the pages performed different media operations"
    );
    assert_eq!(small.count("read", "pages/slots"), 0, "open read a page");
    assert_eq!(small.count("read", "manifest"), 1);
    assert_eq!(small.count("read", "pages/index"), 1);
    assert!(
        small.count("read", "wal") <= 2,
        "open read {} WAL segments",
        small.count("read", "wal")
    );
    assert!(
        small.total("read") <= 4,
        "open read {} artifacts: {small:?}",
        small.total("read")
    );
    for page in [small_page, large_page] {
        assert_eq!(
            (page.count("read", "pages/slots"), page.total("read")),
            (1, 1)
        );
    }
}

#[test]
fn cold_reopen_reads_flat_metadata_before_the_first_page_at_1x_and_10x() {
    let reopened = |leaves| {
        let disk = RamDisk::new();
        build(RamMedia::new(&disk), leaves);
        reopen(RamMedia::new(&disk))
    };
    assert_flat(reopened(4), reopened(40));
}

#[test]
fn cold_reopen_on_fs_media_reads_flat_metadata_before_the_first_page_at_1x_and_10x() {
    let reopened = |leaves| {
        let dir = scratch_dir(&format!("cold-reopen-{leaves}"));
        build(FsMedia::open(&dir).unwrap(), leaves);
        reopen(FsMedia::open(&dir).unwrap())
    };
    assert_flat(reopened(4), reopened(40));
}
