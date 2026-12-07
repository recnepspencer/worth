//! The bytes one artifact write effect carries, and where the digest its
//! completion receipt reports for them comes from.
//!
//! Raw bytes are hashed with SHA-256 here, after the effect, as every raw
//! write always was. A sealed `WRSTWAL1` frame already carries its identity:
//! the digest of its sealed fixed-size header, whose CRC32C seal covers the
//! payload. Only the physical-format sealer builds an `EncodedWalFrameV1`, and
//! its one immutable allocation cannot change after sealing, so the receipt
//! reports that identity and no frame byte is hashed. A caller cannot name a
//! digest: it can hand over raw bytes, which are hashed, or a sealed frame,
//! whose identity is the sealer's.
use sha2::{Digest, Sha256};
use worth_store_physical_format::wal_frame::EncodedWalFrameV1;

#[derive(Clone, Copy)]
pub(super) struct ArtifactWritePayload<'a> {
    bytes: &'a [u8],
    receipt_digest: ReceiptDigest,
}

/// How the receipt's digest of the written bytes is established.
#[derive(Clone, Copy)]
enum ReceiptDigest {
    /// Hashed by the backend over the bytes it wrote.
    HashedAfterEffect,
    /// The frame identity the WAL frame encoder sealed for exactly these bytes.
    SealedByEncoder([u8; 32]),
}

impl<'a> ArtifactWritePayload<'a> {
    pub(super) const fn raw(bytes: &'a [u8]) -> Self {
        Self {
            bytes,
            receipt_digest: ReceiptDigest::HashedAfterEffect,
        }
    }

    pub(super) fn sealed_wal_frame(frame: &'a EncodedWalFrameV1) -> Self {
        Self {
            bytes: frame.bytes(),
            receipt_digest: ReceiptDigest::SealedByEncoder(frame.frame_digest()),
        }
    }

    pub(super) const fn bytes(self) -> &'a [u8] {
        self.bytes
    }

    /// SHA-256 of raw `bytes`, computed now; a sealed frame's carried identity.
    pub(super) fn receipt_digest(self) -> [u8; 32] {
        match self.receipt_digest {
            ReceiptDigest::HashedAfterEffect => Sha256::digest(self.bytes).into(),
            ReceiptDigest::SealedByEncoder(digest) => digest,
        }
    }
}

#[cfg(test)]
#[path = "artifact_write_payload_tests.rs"]
mod tests;
