//! Gate: lazy `WRSTPIX2` cold open stays O(1) in heap allocations and media
//! bytes read between a 1x and 10x store, and `checkpoint` physically truncates
//! `pages/slots.dat` while preserving generation monotonicity against stale refs.

use std::fs;
use std::path::Path;

use store_perf_court::{allocations_during, peak_bytes_during, TalliedMedia};
use worth_store::{Durability, Error, FsMedia, Media, PageRef, RamDisk, RamMedia, Store};

use crate::{config, scratch_dir};

fn build_chain(media: impl Media + 'static, rounds: usize, leaves: usize) {
    let (store, _) = Store::open(media, config()).unwrap();
    let mut root: Option<PageRef> = None;
    for round in 0..rounds {
        let mut links: Vec<PageRef> = (0..leaves)
            .map(|leaf| {
                store
                    .pages()
                    .write(&[((round + leaf) & 0xff) as u8; 2048], &[])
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

fn measure_cold_open(media: impl Media + 'static) -> (usize, u64, u64) {
    let media = TalliedMedia::new(media);
    let (((store, recovery), count), peak) =
        peak_bytes_during(|| allocations_during(|| Store::open(media, config()).unwrap()));
    let read_bytes = store.media_counters().read_bytes;
    let root = recovery.roots()[0];
    let body = store.pages().read(root).unwrap();
    assert_eq!(body.len(), 8);
    (peak, count, read_bytes)
}

#[test]
fn cold_open_heap_and_reads_stay_flat_from_1x_to_10x_pages() {
    let (small_disk, large_disk) = (RamDisk::new(), RamDisk::new());
    build_chain(RamMedia::new(&small_disk), 40, 10); // ~440 pages
    build_chain(RamMedia::new(&large_disk), 40, 100); // ~4,040 pages (10x)

    let (small_peak, small_allocs, small_bytes) = measure_cold_open(RamMedia::new(&small_disk));
    let (large_peak, large_allocs, large_bytes) = measure_cold_open(RamMedia::new(&large_disk));

    assert!(
        large_peak <= small_peak + 8 * 1024,
        "cold open peak heap grew with store size: 1x={small_peak} B vs 10x={large_peak} B"
    );
    assert!(
        large_allocs <= small_allocs + 16,
        "cold open allocations grew with store size: 1x={small_allocs} vs 10x={large_allocs}"
    );
    assert!(
        large_bytes <= small_bytes + 4096,
        "cold open read bytes grew with store size: 1x={small_bytes} B vs 10x={large_bytes} B"
    );
}

fn slots_len(dir: &Path) -> u64 {
    fs::metadata(dir.join("pages/slots.dat"))
        .map(|m| m.len())
        .unwrap_or(0)
}

#[test]
fn checkpoint_truncates_slots_tail_and_blocks_stale_references_on_fs_media() {
    let dir = scratch_dir("tail-truncation");
    let (store, _) = Store::open(FsMedia::open(&dir).unwrap(), config()).unwrap();
    let old_leaves: Vec<PageRef> = (0..256)
        .map(|i| store.pages().write(&[i as u8; 3000], &[]).unwrap())
        .collect();
    let old_root = store.pages().write(b"old-root", &old_leaves).unwrap();
    drop(store.commit(b"v1", Durability::StrictFullSync, ()).unwrap());
    store.checkpoint(&[old_root], store.last_lsn()).unwrap();

    let grown = slots_len(&dir);
    assert!(
        grown > 256 * 4096,
        "expected > 256 slots on disk, got {grown} bytes"
    );

    // Replace with a tiny root; the 257 old slots are unpinned and retire.
    // Note: the new root allocates at slot 257 first, then a second swap moves
    // it to slot 0 so the entire tail trims down to 1 slot.
    let small_a = store.pages().write(b"small-a", &[]).unwrap();
    drop(store.commit(b"v2", Durability::StrictFullSync, ()).unwrap());
    let r1 = store.reclaim_pages(&[small_a], store.last_lsn()).unwrap();
    assert_eq!(r1.retired_pages, 257);

    // Slot 0 is now free; writing `small_b` reuses slot 0, and reclaiming
    // with only `small_b` retires `small_a` at slot 257 and trims slots 1..=257.
    let small_b = store.pages().write(b"small-b", &[]).unwrap();
    assert_eq!(small_b.slot(), 0);
    assert!(small_b.generation() > old_leaves[0].generation());
    drop(store.commit(b"v3", Durability::StrictFullSync, ()).unwrap());
    store.reclaim_pages(&[small_b], store.last_lsn()).unwrap();

    let shrunk = slots_len(&dir);
    assert_eq!(
        shrunk, 4096,
        "slots.dat should physically truncate to 1 slot (4096 B), got {shrunk} B"
    );
    assert!(matches!(
        store.pages().read(old_leaves[0]),
        Err(Error::StaleGeneration { .. })
    ));
    assert!(matches!(
        store.pages().read(old_leaves[200]),
        Err(Error::PageMissing { .. })
    ));
    drop(store);

    // Reopen cold, verify `small_b` survives and newly allocated slot 1 gets
    // a strictly higher generation than the trimmed `old_leaves[1]`.
    let (reopened, recovery) = Store::open(FsMedia::open(&dir).unwrap(), config()).unwrap();
    assert_eq!(recovery.roots(), &[small_b]);
    assert_eq!(&*reopened.pages().read(small_b).unwrap(), b"small-b");
    let fresh = reopened.pages().write(b"fresh-after-trim", &[]).unwrap();
    assert_eq!(fresh.slot(), 1);
    assert!(
        fresh.generation() > old_leaves[1].generation(),
        "trimmed slot reused without advancing min_new_generation"
    );
    assert!(matches!(
        reopened.pages().read(old_leaves[1]),
        Err(Error::StaleGeneration { .. })
    ));
}
