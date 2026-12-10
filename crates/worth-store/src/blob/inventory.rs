//! What the blob store holds, for operators and tools: counts and bytes,
//! never the private layout of its files.

use worth_id::usize_to_u64;

use crate::blob::segment::chunk_payload;
use crate::blob::{BlobId, BlobStore, QUARANTINE_DIR};
use crate::Error;

/// A census of the blob store.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct BlobInventory {
    pub blobs: u64,
    /// Distinct stored chunks, and their bytes.
    pub chunks: u64,
    pub chunk_bytes: u64,
    /// Segment files, and every byte they take on the media.
    pub segments: u64,
    pub segment_bytes: u64,
    /// Segment bytes no stored chunk or object needs any more: what
    /// unlinking and compaction can still reclaim.
    pub dead_bytes: u64,
    /// Uploads that can be resumed.
    pub staged_leases: u64,
    /// Chunks scrubbing or a read found corrupt and set aside.
    pub quarantined: u64,
}

impl BlobStore {
    /// Every stored blob, in id order.
    pub fn blob_ids(&self) -> Vec<BlobId> {
        self.inner
            .state_unchecked()
            .index
            .objects
            .keys()
            .copied()
            .collect()
    }

    /// The SHA-256 digest of every stored chunk, in order.
    pub fn chunk_digests(&self) -> Vec<[u8; 32]> {
        self.inner
            .state_unchecked()
            .index
            .chunks
            .keys()
            .copied()
            .collect()
    }

    pub fn inventory(&self) -> Result<BlobInventory, Error> {
        let quarantined = usize_to_u64(self.inner.media.list(QUARANTINE_DIR)?.len());
        let state = self.inner.state_unchecked();
        let index = &state.index;
        let staged = state.leases.values().filter(|open| !open.attached).count();
        Ok(BlobInventory {
            blobs: usize_to_u64(index.objects.len()),
            chunks: usize_to_u64(index.chunks.len()),
            chunk_bytes: index.chunks.values().map(|at| chunk_payload(*at)).sum(),
            segments: usize_to_u64(index.segments.len()),
            segment_bytes: index.segments.values().map(|segment| segment.len).sum(),
            dead_bytes: index.segments.values().map(|segment| segment.dead()).sum(),
            staged_leases: usize_to_u64(staged),
            quarantined,
        })
    }
}
