//! One WAL v1 frame assembled in a writer-owned buffer.
//!
//! The buffer holds the header slot, then the payload the writer appends.
//! Sealing writes the header into its slot and appends the footer, so the
//! payload is hashed where it already lies instead of being copied into a
//! second frame buffer first. The sealed bytes are exactly the bytes
//! `encode_wal_frame_v1` produces for the same coordinates, identity and
//! payload.
use std::sync::Arc;

use sha2::{Digest, Sha256};

use super::header::write_header;
use super::{
    decode_wal_frame_v1_header, wal_frame_v1_declared_identity_digest, EncodedWalFrameV1,
    WalFrameV1Denial, WalFrameV1Header, WalSegmentIdentity, WAL_FRAME_V1_FOOTER_BYTES,
    WAL_FRAME_V1_HEADER_BYTES,
};

/// The segment and LSN range one frame declares, checked as frame encoding
/// checks them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WalFrameV1Coordinates {
    identity: WalSegmentIdentity,
    lsn_start: u64,
    lsn_end: u64,
}

impl WalFrameV1Coordinates {
    pub const fn new(
        segment_id: u64,
        generation: u64,
        lsn_start: u64,
        lsn_end: u64,
    ) -> Result<Self, WalFrameV1Denial> {
        if segment_id == 0 {
            return Err(WalFrameV1Denial::InvalidSegmentIdentity);
        }
        if generation == 0 {
            return Err(WalFrameV1Denial::InvalidGeneration);
        }
        let identity = WalSegmentIdentity::new(segment_id, generation)
            .expect("nonzero WAL segment coordinates form canonical identity");
        if lsn_start >= lsn_end {
            return Err(WalFrameV1Denial::InvalidLsnRange);
        }
        Ok(Self {
            identity,
            lsn_start,
            lsn_end,
        })
    }
}

/// A frame under construction: the header slot, then the appended payload.
pub struct WalFrameV1Assembly<'b> {
    frame: &'b mut Vec<u8>,
}

impl<'b> WalFrameV1Assembly<'b> {
    /// Starts a frame in the empty `frame` by reserving its header slot.
    pub fn begin(frame: &'b mut Vec<u8>) -> Self {
        assert!(frame.is_empty(), "a WAL frame assembly starts empty");
        frame.resize(WAL_FRAME_V1_HEADER_BYTES, 0);
        Self { frame }
    }

    /// The buffer the payload is appended to, after the header slot. Sealing
    /// overwrites the whole slot, so a payload writer cannot change it.
    pub fn payload_writer(&mut self) -> &mut Vec<u8> {
        self.frame
    }

    /// Writes the header over its slot and appends the footer. The payload is
    /// every byte after the slot; an empty payload, including a buffer cut
    /// into the slot, is refused.
    pub fn seal(
        self,
        coordinates: WalFrameV1Coordinates,
        declared_identity: &[u8],
    ) -> Result<SealedWalFrameV1<'b>, WalFrameV1Denial> {
        let payload = self
            .frame
            .get(WAL_FRAME_V1_HEADER_BYTES..)
            .filter(|payload| !payload.is_empty())
            .ok_or(WalFrameV1Denial::EmptyPayload)?;
        let header_bytes = write_header(
            coordinates.identity.segment().get(),
            coordinates.identity.generation().get(),
            coordinates.lsn_start,
            coordinates.lsn_end,
            wal_frame_v1_declared_identity_digest(declared_identity),
            Sha256::digest(payload).into(),
            payload.len(),
        );
        self.frame[..WAL_FRAME_V1_HEADER_BYTES].copy_from_slice(&header_bytes);
        let mut digest = Sha256::new();
        digest.update(&*self.frame);
        let footer: [u8; WAL_FRAME_V1_FOOTER_BYTES] = digest.clone().finalize().into();
        self.frame.extend_from_slice(&footer);
        digest.update(footer);
        Ok(SealedWalFrameV1 {
            bytes: self.frame,
            header: decode_wal_frame_v1_header(&header_bytes)
                .expect("checked coordinates and a nonempty payload write an admissible header"),
            frame_digest: digest.finalize().into(),
        })
    }
}

/// A sealed frame still lying in its writer's buffer.
pub struct SealedWalFrameV1<'b> {
    bytes: &'b [u8],
    header: WalFrameV1Header,
    frame_digest: [u8; 32],
}

impl SealedWalFrameV1<'_> {
    pub fn bytes(&self) -> &[u8] {
        self.bytes
    }

    pub const fn header(&self) -> WalFrameV1Header {
        self.header
    }

    /// SHA-256 of the complete frame, footer included.
    pub const fn frame_digest(&self) -> [u8; 32] {
        self.frame_digest
    }

    /// Copies the sealed bytes once into one immutable allocation that every
    /// later reader shares, leaving the writer's buffer free for reuse.
    pub fn share(self) -> EncodedWalFrameV1 {
        EncodedWalFrameV1::from_sealed(Arc::from(self.bytes), self.header, self.frame_digest)
    }
}

#[cfg(test)]
#[path = "assembly_tests.rs"]
mod tests;
