//! Blob upload cost at two sizes, 1 MiB (16 chunks) and 10 MiB (160), each
//! upload followed by a checkpoint: every chunk byte is written once (no
//! redo copy, no per-chunk files), durability barriers grow with the bytes
//! over the batch size, never with the chunk count, and lease-log bytes
//! grow linearly with the chunks.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use worth_store::{
    AchievedDurability, Error, Media, MediaCounterObserver, MediaCounterSnapshot, RamDisk,
    RamMedia, Store, SyncStrength,
};

use crate::{config, Seed};

const CHUNK: u64 = 64 << 10;
/// Sixteen chunks a batch, so 1 MiB is one batch and 10 MiB ten.
const BATCH: u64 = 1 << 20;
/// The short last chunk every upload ends with.
const TAIL: u64 = 1000;

/// Bytes written so far: everywhere, to segments, and to lease logs.
#[derive(Clone, Copy, Debug, Default)]
struct Written {
    all: u64,
    segments: u64,
    leases: u64,
}

/// Counts every byte written (appended, written in place or atomically
/// replaced), by where it went.
struct Ledger<M> {
    inner: M,
    all: Arc<AtomicU64>,
    segments: Arc<AtomicU64>,
    leases: Arc<AtomicU64>,
}

impl<M: Media> Ledger<M> {
    fn count(&self, name: &str, bytes: &[u8]) {
        let len = bytes.len() as u64;
        self.all.fetch_add(len, Ordering::SeqCst);
        if name.starts_with("blobs/segments/") && name.ends_with(".seg") {
            self.segments.fetch_add(len, Ordering::SeqCst);
        }
        if name.starts_with("blobs/leases/") {
            self.leases.fetch_add(len, Ordering::SeqCst);
        }
    }
}

impl<M: Media> Media for Ledger<M> {
    fn lock(&self) -> Result<worth_store::WriterLease, Error> {
        self.inner.lock()
    }

    fn exclude_readers(&self, name: &str) -> Result<Option<worth_store::ReaderExclusion>, Error> {
        self.inner.exclude_readers(name)
    }

    fn read_range(&self, name: &str, offset: u64, len: usize) -> Result<Vec<u8>, Error> {
        self.inner.read_range(name, offset, len)
    }

    fn write_at(&self, name: &str, offset: u64, bytes: &[u8]) -> Result<(), Error> {
        self.count(name, bytes);
        self.inner.write_at(name, offset, bytes)
    }

    fn append(&self, name: &str, bytes: &[u8]) -> Result<u64, Error> {
        self.count(name, bytes);
        self.inner.append(name, bytes)
    }

    fn sync(&self, name: &str, strength: SyncStrength) -> Result<AchievedDurability, Error> {
        self.inner.sync(name, strength)
    }

    fn sync_namespace(&self, dir: &str) -> Result<(), Error> {
        self.inner.sync_namespace(dir)
    }

    fn atomic_replace(&self, name: &str, bytes: &[u8]) -> Result<(), Error> {
        self.count(name, bytes);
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

/// Every operation that waits for durability: file and directory syncs,
/// and the atomic replaces, truncations and removals that each sync.
fn barriers(ops: &MediaCounterSnapshot) -> u64 {
    ops.syncs() + ops.atomic_replaces + ops.truncations + ops.removals
}

/// What one upload of `chunks` chunks and a short tail, and the checkpoint
/// after it, cost.
#[derive(Debug)]
struct Upload {
    raw: u64,
    written: Written,
    upload_barriers: u64,
    checkpoint_barriers: u64,
}

impl Upload {
    fn barriers(&self) -> u64 {
        self.upload_barriers + self.checkpoint_barriers
    }

    /// Bytes written to the media over the blob's own bytes.
    fn amplification(&self) -> f64 {
        self.written.all as f64 / self.raw as f64
    }
}

/// What a checkpoint with no blob work costs.
fn idle_checkpoint_barriers() -> u64 {
    let (idle, _) = Store::open(RamMedia::new(&RamDisk::new()), config(1)).unwrap();
    let before = idle.media_counters();
    idle.checkpoint(&[], idle.last_lsn()).unwrap();
    barriers(&idle.media_counters().since(&before))
}

/// Uploads `chunks` fresh chunks and a short tail in 100 KiB pushes, then
/// checkpoints.
fn upload(chunks: u64) -> Upload {
    let disk = RamDisk::new();
    let [all, segments, leases] = [(); 3].map(|()| Arc::new(AtomicU64::new(0)));
    let media = Ledger {
        inner: RamMedia::new(&disk),
        all: all.clone(),
        segments: segments.clone(),
        leases: leases.clone(),
    };
    let (store, _) = Store::open(media, config(1).with_blob_batch_bytes(BATCH as usize)).unwrap();
    let raw = chunks * CHUNK + TAIL;
    let bytes = Seed::new(chunks).bytes(raw as usize);
    all.store(0, Ordering::SeqCst);
    let before = store.media_counters();
    let mut writer = store.blobs().writer().unwrap();
    for piece in bytes.chunks(100 << 10) {
        writer.push(piece).unwrap();
    }
    let blob = writer.commit().unwrap();
    let uploaded = store.media_counters();
    store.checkpoint(&[], store.last_lsn()).unwrap();
    let checkpointed = store.media_counters();
    assert_eq!(store.blobs().read_all(blob).unwrap(), bytes);
    Upload {
        raw,
        written: Written {
            all: all.load(Ordering::SeqCst),
            segments: segments.load(Ordering::SeqCst),
            leases: leases.load(Ordering::SeqCst),
        },
        upload_barriers: barriers(&uploaded.since(&before)),
        checkpoint_barriers: barriers(&checkpointed.since(&uploaded)),
    }
}

#[test]
fn every_chunk_byte_is_written_once() {
    for chunks in [16, 160] {
        let run = upload(chunks);
        assert!(
            run.amplification() <= 1.15,
            "{chunks} chunks: {} bytes written for {} (upload and checkpoint)",
            run.written.all,
            run.raw
        );
        // A chunk frame adds 41 bytes to 64 KiB; the object record 32 per chunk.
        assert!(
            run.written.segments <= run.raw + chunks * 80 + 512,
            "{chunks} chunks: {} segment bytes for {}: no redo copy",
            run.written.segments,
            run.raw
        );
    }
}

#[test]
fn barriers_across_upload_and_checkpoint_scale_with_batches_not_chunks() {
    let idle = idle_checkpoint_barriers();
    let (small, large) = (upload(16), upload(160));
    for (run, chunks) in [(&small, 16_u64), (&large, 160)] {
        let batches = (chunks * CHUNK).div_ceil(BATCH);
        // Per batch: one segment sync and one lease-log sync. Once: the
        // segment's header, the log's directory, the commit's segment sync
        // and log removal, and the checkpoint's one segment index file.
        assert!(
            run.barriers() <= 2 * batches + 5 + idle,
            "{chunks} chunks: {} barriers ({} upload, {} checkpoint) for {batches} batches",
            run.barriers(),
            run.upload_barriers,
            run.checkpoint_barriers
        );
        assert!(
            run.checkpoint_barriers <= idle + 2,
            "{chunks} chunks: the checkpoint syncs at most the active segment and \
             writes one index file: {} vs {idle} idle",
            run.checkpoint_barriers
        );
    }
    assert!(
        large.barriers() - small.barriers() <= 2 * ((9 << 20) / BATCH),
        "9 MiB more costs at most two barriers per extra batch: {} vs {}",
        small.barriers(),
        large.barriers()
    );
}

#[test]
fn lease_log_bytes_grow_linearly_with_the_upload() {
    let (small, large) = (upload(16), upload(160));
    let per_chunk = |run: &Upload, chunks: u64| run.written.leases as f64 / chunks as f64;
    let slope = per_chunk(&large, 160) / per_chunk(&small, 16);
    assert!(
        slope <= 1.25,
        "per-chunk lease bytes {:.1} at 16 chunks, {:.1} at 160 (slope {slope:.3})",
        per_chunk(&small, 16),
        per_chunk(&large, 160)
    );
    for (run, chunks) in [(&small, 16_u64), (&large, 160)] {
        assert!(
            run.written.leases <= 32 * chunks + 13 * chunks.div_ceil(16) + 29,
            "{chunks} chunks: the log carries ids, never chunk bytes: {}",
            run.written.leases
        );
    }
}
