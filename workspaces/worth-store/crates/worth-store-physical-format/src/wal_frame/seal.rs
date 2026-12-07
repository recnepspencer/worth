//! The one WAL v1 checksum: a CRC32C seal over the header bytes before the
//! seal, then the payload. No WAL frame byte is hashed with SHA-256; only the
//! small declared identity is.
use sha2::{Digest, Sha256};

use super::{
    WalFrameV1Denial, WalFrameV1Header, WAL_FRAME_V1_HEADER_BYTES, WAL_FRAME_V1_SEAL_OFFSET,
};
use crate::record_framing::crc32c::Crc32cStream;

/// SHA-256 of the declared identity bytes the header names. These are a short
/// identity string, never the payload.
pub fn wal_frame_v1_declared_identity_digest(identity: &[u8]) -> [u8; 32] {
    Sha256::digest(identity).into()
}

/// The seal of `header` and `payload`: one CRC32C pass over both.
pub(super) fn wal_frame_v1_seal(header: &[u8; WAL_FRAME_V1_HEADER_BYTES], payload: &[u8]) -> u32 {
    let mut seal = WalFrameV1SealCalculator::new(header);
    seal.crc.update(payload);
    seal.crc.finish()
}

/// Incremental WAL v1 seal calculation for bounded streaming readers: one
/// CRC32C pass however the payload arrives.
pub struct WalFrameV1SealCalculator {
    crc: Crc32cStream,
    observed_payload_bytes: u64,
}

impl WalFrameV1SealCalculator {
    pub fn new(header: &[u8; WAL_FRAME_V1_HEADER_BYTES]) -> Self {
        let mut crc = Crc32cStream::begin();
        crc.update(&header[..WAL_FRAME_V1_SEAL_OFFSET]);
        Self {
            crc,
            observed_payload_bytes: 0,
        }
    }

    pub fn update_payload(&mut self, bytes: &[u8]) -> Result<(), WalFrameV1Denial> {
        self.observed_payload_bytes = self
            .observed_payload_bytes
            .checked_add(bytes.len() as u64)
            .ok_or(WalFrameV1Denial::PayloadLengthMismatch)?;
        self.crc.update(bytes);
        Ok(())
    }

    /// Finishes the seal and compares it with the one the header stores.
    pub fn finish(self, header: WalFrameV1Header) -> Result<u32, WalFrameV1Denial> {
        let calculated = self.finish_calculation(header)?;
        if calculated != header.seal() {
            return Err(WalFrameV1Denial::ChecksumMismatch);
        }
        Ok(calculated)
    }

    /// Finishes the seal over exactly the declared payload length without
    /// comparing it, for owners that report the mismatch themselves.
    pub fn finish_calculation(self, header: WalFrameV1Header) -> Result<u32, WalFrameV1Denial> {
        if self.observed_payload_bytes != header.payload_bytes() {
            return Err(WalFrameV1Denial::PayloadLengthMismatch);
        }
        Ok(self.crc.finish())
    }
}
