//! The content-addressed blob store.
//!
//! A blob is cut into 64 KiB chunks, each stored once under the SHA-256 of
//! its bytes in a 4096-way fanout of directories (`blobs/chunks/abc/abc…`),
//! and described by an object record named by the SHA-256 of the whole blob.
//! Identical chunks and identical blobs are stored once, whoever wrote them.

mod gc;
mod lease;
mod object;
mod reader;
mod scrub;
mod store;
mod writer;

pub use gc::{ReclaimLimits, ReclaimReport};
pub use reader::BlobReader;
pub use scrub::ScrubReport;
pub use store::BlobStore;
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

pub(crate) fn parse_hex(text: &str) -> Option<[u8; 32]> {
    if text.len() != 64 {
        return None;
    }
    let mut out = [0; 32];
    for (at, byte) in out.iter_mut().enumerate() {
        *byte = u8::from_str_radix(text.get(2 * at..2 * at + 2)?, 16).ok()?;
    }
    (hex(&out) == text).then_some(out)
}

pub(crate) const CHUNKS_DIR: &str = "blobs/chunks";
pub(crate) const OBJECTS_DIR: &str = "blobs/objects";
pub(crate) const LEASES_DIR: &str = "blobs/leases";
pub(crate) const QUARANTINE_DIR: &str = "blobs/quarantine";

/// `dir/abc/abcdef…`: the first three hex digits pick one of 4096 directories.
pub(crate) fn fanout_name(dir: &str, id: &[u8; 32]) -> String {
    let hex = hex(id);
    format!("{dir}/{}/{hex}", &hex[..3])
}

/// The first eight bytes of an id: the opaque key the reclamation validator
/// compares (a collision only ever protects more).
pub(crate) fn span_key(id: &[u8; 32]) -> u64 {
    let [b0, b1, b2, b3, b4, b5, b6, b7, ..] = *id;
    u64::from_le_bytes([b0, b1, b2, b3, b4, b5, b6, b7])
}
