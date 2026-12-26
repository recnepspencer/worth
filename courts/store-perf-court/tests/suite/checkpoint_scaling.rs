//! Gate: `Store::checkpoint` writes `O(changed_blocks)` copy-on-write 4 KiB
//! index blocks (`WRSTPIX3`) independent of total home size, never blocks
//! concurrent frame-cache hits while `Media::sync` runs, and uncheckpointed
//! rolled blob segments reopen from post-sync `.idx` files.

use std::fs;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Barrier};

use store_perf_court::TalliedMedia;
use worth_store::{
    AchievedDurability, Durability, Error, FsMedia, Media, MediaCounterObserver, PageRef, RamDisk,
    RamMedia, ReaderExclusion, Store, SyncStrength, WriterLease,
};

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

/// Measures reads and writes performed by a 1-page incremental CoW checkpoint
/// on a freshly cold-reopened home.
fn measure_incremental_checkpoint_io(media: impl Media + 'static) -> (u64, u64, u64) {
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
    let spent = store.media_counters().since(&before_counters);
    let block_writes = spent_tally.count("write", "pages/blocks");
    assert_eq!(
        block_writes, 1,
        "1-page update should append dirty CoW blocks in one write_at (got {block_writes})"
    );
    (spent.read_bytes, spent.write_bytes, block_writes)
}

#[test]
fn incremental_cow_checkpoint_writes_scale_with_changed_blocks_at_1x_and_10x() {
    let disk_1x = RamDisk::new();
    build_wide_dag(RamMedia::new(&disk_1x), 40, 10); // ~440 pages
    let (reads_1x, writes_1x, _) = measure_incremental_checkpoint_io(RamMedia::new(&disk_1x));

    let disk_10x = RamDisk::new();
    build_wide_dag(RamMedia::new(&disk_10x), 40, 100); // ~4,040 pages (10x)
    let (reads_10x, writes_10x, _) = measure_incremental_checkpoint_io(RamMedia::new(&disk_10x));

    // A 1-page update touches 1 leaf block + 1 internal block (8 KiB) + <= 4 KiB
    // index root + 4 KiB page slot + small WAL/manifest — flat between 1x and 10x.
    assert!(
        writes_10x <= writes_1x + 4096,
        "10x home checkpoint rewrote full index instead of O(changed_blocks): \
         1x={writes_1x} B vs 10x={writes_10x} B"
    );
    assert!(
        writes_10x <= 32 * 1024,
        "1-page CoW checkpoint wrote too many bytes on 4,040-page home: {writes_10x} B"
    );
    assert!(
        reads_10x <= reads_1x + 8192,
        "10x home incremental checkpoint amplified reads: 1x={reads_1x} B vs 10x={reads_10x} B"
    );

    // Same O(changed_blocks) write bound on real FsMedia.
    let dir = scratch_dir("checkpoint-cow-10x");
    build_wide_dag(FsMedia::open(&dir).unwrap(), 40, 100);
    let (_, fs_writes_10x, _) = measure_incremental_checkpoint_io(FsMedia::open(&dir).unwrap());
    assert!(
        fs_writes_10x <= 32 * 1024,
        "1-page CoW checkpoint on FsMedia wrote {fs_writes_10x} B (expected <= 32 KiB)"
    );
}

struct SyncBarrierMedia {
    inner: RamMedia,
    armed: Arc<AtomicBool>,
    in_sync: Arc<Barrier>,
    release: Arc<Barrier>,
}

impl Media for SyncBarrierMedia {
    fn lock(&self) -> Result<WriterLease, Error> {
        self.inner.lock()
    }
    fn exclude_readers(&self, name: &str) -> Result<Option<ReaderExclusion>, Error> {
        self.inner.exclude_readers(name)
    }
    fn read_range(&self, name: &str, offset: u64, len: usize) -> Result<Vec<u8>, Error> {
        self.inner.read_range(name, offset, len)
    }
    fn write_at(&self, name: &str, offset: u64, bytes: &[u8]) -> Result<(), Error> {
        self.inner.write_at(name, offset, bytes)
    }
    fn append(&self, name: &str, bytes: &[u8]) -> Result<u64, Error> {
        self.inner.append(name, bytes)
    }
    fn sync(&self, name: &str, strength: SyncStrength) -> Result<AchievedDurability, Error> {
        if name.starts_with("pages/blocks-") && self.armed.swap(false, Ordering::SeqCst) {
            self.in_sync.wait();
            self.release.wait();
        }
        self.inner.sync(name, strength)
    }
    fn sync_namespace(&self, dir: &str) -> Result<(), Error> {
        self.inner.sync_namespace(dir)
    }
    fn atomic_replace(&self, name: &str, bytes: &[u8]) -> Result<(), Error> {
        self.inner.atomic_replace(name, bytes)
    }
    fn truncate(&self, name: &str, len: u64) -> Result<(), Error> {
        self.inner.truncate(name, len)
    }
    fn remove(&self, name: &str) -> Result<(), Error> {
        self.inner.remove(name)
    }
    fn list(&self, dir: &str) -> Result<Vec<String>, Error> {
        self.inner.list(dir)
    }
    fn stat(&self, name: &str) -> Result<Option<u64>, Error> {
        self.inner.stat(name)
    }
    fn observer(&self) -> MediaCounterObserver {
        self.inner.observer()
    }
}

#[test]
fn concurrent_frame_cache_reads_never_stall_while_checkpoint_fsync_blocks() {
    let disk = RamDisk::new();
    let armed = Arc::new(AtomicBool::new(false));
    let in_sync = Arc::new(Barrier::new(2));
    let release = Arc::new(Barrier::new(2));
    let media = SyncBarrierMedia {
        inner: RamMedia::new(&disk),
        armed: Arc::clone(&armed),
        in_sync: Arc::clone(&in_sync),
        release: Arc::clone(&release),
    };
    let (store, _) = Store::open(media, config()).unwrap();
    let store = Arc::new(store);

    let warm = store.pages().write(b"hot-cached-page", &[]).unwrap();
    drop(
        store
            .commit(b"seed", Durability::StrictFullSync, ())
            .unwrap(),
    );
    store.checkpoint(&[warm], store.last_lsn()).unwrap();
    // Ensure `warm` is hot in the frame cache.
    assert_eq!(&*store.pages().read(warm).unwrap(), b"hot-cached-page");

    let dirty = store.pages().write(b"new-root", &[warm]).unwrap();
    drop(
        store
            .commit(b"update", Durability::StrictFullSync, ())
            .unwrap(),
    );

    // Park checkpoint inside `Media::sync("pages/blocks-...")`; if the page mutex
    // were held across sync/encoding, every read below would deadlock on the barrier.
    armed.store(true, Ordering::SeqCst);
    let ckpt_store = Arc::clone(&store);
    let ckpt = std::thread::spawn(move || ckpt_store.checkpoint(&[dirty], ckpt_store.last_lsn()));

    in_sync.wait();
    let before_reads = store.media_counters().reads;
    for _ in 0..256 {
        assert_eq!(&*store.pages().read(warm).unwrap(), b"hot-cached-page");
    }
    assert_eq!(
        store.media_counters().reads,
        before_reads,
        "warm reads must hit the frame cache without blocking on checkpoint sync"
    );
    release.wait();

    ckpt.join().unwrap().unwrap();
    assert_eq!(&*store.pages().read(dirty).unwrap(), b"new-root");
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
    assert!(
        seg_reads <= (idx_count as u64) + 3,
        "reopen performed {seg_reads} reads across blobs/segments (expected <= {}): {open_ops:?}",
        idx_count + 3
    );
    for (id, payload) in ids {
        assert_eq!(reopened.blobs().read_all(id).unwrap(), payload);
    }
}
