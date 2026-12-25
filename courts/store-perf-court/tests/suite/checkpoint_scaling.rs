//! Gate: `Store::checkpoint` loads the published `WRSTPIX2` page index in a
//! single sequential pass without `BlockCache` thrashing or read amplification,
//! and uncheckpointed rolled blob segments reopen from post-sync `.idx` files
//! plus bounded buffered active-tail scanning.

use std::fs;
use std::path::Path;

use store_perf_court::TalliedMedia;
use worth_store::{Durability, FsMedia, Media, PageRef, RamDisk, RamMedia, Store};

use crate::{config, scratch_dir};

fn build_wide_dag(media: impl Media + 'static, rounds: usize, leaves: usize) -> PageRef {
    let (store, _) = Store::open(media, config()).unwrap();
    let mut prev: Option<PageRef> = None;
    for round in 0..rounds {
        let mut links: Vec<PageRef> = (0..leaves)
            .map(|leaf| {
                store
                    .pages()
                    .write(&[((round + leaf) & 0xff) as u8; 512], &[])
                    .unwrap()
            })
            .collect();
        links.extend(prev);
        let next = store
            .pages()
            .write(&(round as u64).to_le_bytes(), &links)
            .unwrap();
        drop(
            store
                .commit(b"dag-round", Durability::StrictFullSync, ())
                .unwrap(),
        );
        store.checkpoint(&[next], store.last_lsn()).unwrap();
        prev = Some(next);
    }
    prev.expect("at least one round")
}

fn measure_checkpoint_index_reads(media: impl Media + 'static, index_len: u64) -> (u64, u64) {
    let tallied = TalliedMedia::new(media);
    let tally = tallied.tally();
    let (store, recovery) = Store::open(tallied, config()).unwrap();
    let prev_root = recovery.roots()[0];
    let fresh = store
        .pages()
        .write(b"one-row-update", &[prev_root])
        .unwrap();
    drop(
        store
            .commit(b"one-row", Durability::StrictFullSync, ())
            .unwrap(),
    );
    let before_tally = tally();
    let before_counters = store.media_counters();
    store.checkpoint(&[fresh], store.last_lsn()).unwrap();
    let spent_tally = tally().since(&before_tally);
    let spent_bytes = store.media_counters().since(&before_counters).read_bytes;
    let index_reads = spent_tally.count("read", "pages/index");
    assert!(
        index_reads <= 1,
        "checkpoint read pages/index {index_reads} times (expected single sequential bulk read)"
    );
    assert!(
        spent_bytes <= index_len + 4096,
        "checkpoint amplified reads: {spent_bytes} B read for {index_len} B index"
    );
    (index_reads, spent_bytes)
}

fn published_index_len_ram(disk: &RamDisk) -> u64 {
    let media = RamMedia::new(disk);
    let name = media
        .list("pages")
        .unwrap()
        .into_iter()
        .find(|n| n.starts_with("index-"))
        .expect("published index");
    media.stat(&format!("pages/{name}")).unwrap().unwrap()
}

fn published_index_len_fs(dir: &Path) -> u64 {
    fs::read_dir(dir.join("pages"))
        .unwrap()
        .flatten()
        .find(|e| e.file_name().to_string_lossy().starts_with("index-"))
        .expect("published index")
        .metadata()
        .unwrap()
        .len()
}

#[test]
fn checkpoint_reads_index_sequentially_without_amplification_at_1x_and_10x() {
    for (rounds, leaves) in [(40, 10), (40, 100)] {
        let disk = RamDisk::new();
        build_wide_dag(RamMedia::new(&disk), rounds, leaves);
        let len = published_index_len_ram(&disk);
        let (reads, _) = measure_checkpoint_index_reads(RamMedia::new(&disk), len);
        assert_eq!(reads, 1, "rounds={rounds} leaves={leaves}");
    }

    let dir = scratch_dir("checkpoint-bulk-10x");
    build_wide_dag(FsMedia::open(&dir).unwrap(), 40, 100);
    let len = published_index_len_fs(&dir);
    let (reads, _) = measure_checkpoint_index_reads(FsMedia::open(&dir).unwrap(), len);
    assert_eq!(reads, 1);
}

#[test]
fn uncheckpointed_rolled_blob_segments_reopen_without_scanning_sealed_segments() {
    let dir = scratch_dir("blob-sealed-idx-reopen");
    let cfg = config().with_blob_segment_bytes(256 << 10);
    let mut ids = Vec::new();
    {
        let (store, _) = Store::open(FsMedia::open(&dir).unwrap(), cfg.clone()).unwrap();
        for i in 0..12u8 {
            let payload = vec![i.wrapping_mul(37).wrapping_add(1); 100_000];
            ids.push((store.blobs().put(&payload).unwrap(), payload));
        }
        // Drop without checkpointing: sealed segments already have post-sync `.idx`.
    }
    let idx_count = fs::read_dir(dir.join("blobs/segments"))
        .unwrap()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().ends_with(".idx"))
        .count();
    assert!(
        idx_count >= 3,
        "expected >= 3 post-sync sealed segment .idx files, got {idx_count}"
    );

    let tallied = TalliedMedia::new(FsMedia::open(&dir).unwrap());
    let tally = tallied.tally();
    let (reopened, _) = Store::open(tallied, cfg).unwrap();
    let open_ops = tally();
    let seg_reads = open_ops.count("read", "blobs/segments");
    // Each sealed segment reads only its small .idx (1 read each); active tail
    // uses the 1 MiB buffered scanner (<= 2 reads).
    assert!(
        seg_reads <= (idx_count as u64) + 3,
        "reopen performed {seg_reads} reads across blobs/segments (expected <= {}): {open_ops:?}",
        idx_count + 3
    );
    for (id, payload) in ids {
        assert_eq!(reopened.blobs().read_all(id).unwrap(), payload);
    }
}
