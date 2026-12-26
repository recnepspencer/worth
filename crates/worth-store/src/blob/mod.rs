//! The content-addressed blob store.
//!
//! A blob is cut into 64 KiB chunks, each stored once under the SHA-256 of
//! its bytes, and described by an object record named by the SHA-256 of the
//! whole blob. Identical chunks and identical blobs are stored once,
//! whoever wrote them. Chunks and object records are frames appended to a
//! few large segment files (see `segment`), found through an in-memory
//! index persisted per segment (see `index`, `index_file`). An upload
//! syncs the active segment once per batch, and its progress is an
//! append-only lease log of chunk ids (see `lease`). Collection drops index
//! entries; `compact` reclaims the segments' disk space. A failed write or
//! sync fuses the store's media (see `FusedMedia`): every later write,
//! read, resume, abort and collection refuses [`crate::Error::Poisoned`]
//! (or [`crate::Error::Crashed`]) until the store reopens; only the
//! inventory views (`inventory`, `blob_ids`, `chunk_digests`,
//! `open_leases`, `staged_leases`) still answer, from the index.

mod compact;
mod copy;
mod frame;
mod gc;
mod index;
mod index_file;
mod inventory;
mod lease;
mod object;
mod overlay;
mod read;
mod reader;
pub(crate) mod recover;
mod scrub;
mod segment;
mod store;
mod stream;
mod sweep;
mod writer;

pub use gc::{ReclaimLimits, ReclaimReport};
pub(crate) use index_file::segment_ids;
pub use inventory::BlobInventory;
pub use reader::{BlobPin, BlobReadView, BlobReader};
pub use scrub::ScrubReport;
pub use store::BlobStore;
pub(crate) use store::{BlobSettings, EpochGate};
pub(crate) use stream::OfferedBlob;
pub use stream::{BlobTransferNeed, BlobTransferOffer};
pub use sweep::BlobSweep;
pub use writer::BlobWriter;

use std::fmt;

use sha2::{Digest, Sha256};

/// The bytes of every chunk but a blob's last.
pub(crate) const CHUNK_BYTES: usize = 64 * 1024;

/// A blob: the SHA-256 of its bytes.
#[derive(Clone, Copy, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct BlobId([u8; 32]);

impl BlobId {
    pub const fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    pub const fn to_bytes(self) -> [u8; 32] {
        self.0
    }
}

impl fmt::Display for BlobId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&hex(&self.0))
    }
}

impl fmt::Debug for BlobId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "BlobId({self})")
    }
}

/// A staging lease: one resumable upload.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct LeaseId(u64);

impl LeaseId {
    pub const fn new(raw: u64) -> Self {
        Self(raw)
    }

    pub const fn get(self) -> u64 {
        self.0
    }
}

/// A chunk: the SHA-256 of its bytes.
pub(crate) type ChunkId = [u8; 32];

pub(crate) fn sha256(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

impl BlobStore {
    /// The id `bytes` are stored under, whether or not they are.
    pub fn content_id(bytes: &[u8]) -> BlobId {
        BlobId(sha256(bytes))
    }
}

/// [`sha256`] of bytes that arrive in pieces: the digest of their
/// concatenation, without holding it.
#[derive(Default)]
pub(crate) struct Sha256Stream(Sha256);

impl Sha256Stream {
    pub(crate) fn update(&mut self, bytes: &[u8]) {
        self.0.update(bytes);
    }

    pub(crate) fn finish(self) -> [u8; 32] {
        self.0.finalize().into()
    }
}

/// [`BlobStore::content_id`] of a blob read chunk by chunk.
pub(crate) fn content_id_of(
    chunks: impl Iterator<Item = Result<Vec<u8>, crate::Error>>,
) -> Result<BlobId, crate::Error> {
    let mut hash = Sha256::new();
    for chunk in chunks {
        hash.update(chunk?);
    }
    Ok(BlobId(hash.finalize().into()))
}

/// Lowercase hexadecimal, two digits per byte.
pub(crate) fn hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    out.extend(
        bytes
            .iter()
            .flat_map(|byte| [byte >> 4, byte & 0xf])
            .filter_map(|nibble| char::from_digit(u32::from(nibble), 16)),
    );
    out
}

pub(crate) const LEASES_DIR: &str = "blobs/leases";
pub(crate) const QUARANTINE_DIR: &str = "blobs/quarantine";

/// The first eight bytes of an id: the opaque key the reclamation validator
/// compares (a collision only ever protects more).
fn span_key(id: &[u8; 32]) -> u64 {
    let [b0, b1, b2, b3, b4, b5, b6, b7, ..] = *id;
    u64::from_le_bytes([b0, b1, b2, b3, b4, b5, b6, b7])
}
