use sha2::{Digest, Sha256};
use worth_foundational_identities::facade::CanonicalDigestId;

use super::{
    WalSegmentIdentity, WAL_FRAME_V1_HEADER_BYTES, WAL_FRAME_V1_SEAL_OFFSET, WAL_FRAME_V1_VERSION,
};
use crate::STORE_FORMAT_VERSION;

const MAGIC: &[u8; 8] = b"WRSTWAL1";
/// The retired pre-consolidation WAL envelope (Law 21): refused, never read.
const RETIRED_MAGIC: &[u8; 8] = b"WORTHWAL";

/// Descriptive fields decoded from one WAL v1 header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WalFrameV1Header {
    identity: WalSegmentIdentity,
    lsn_start: u64,
    lsn_end: u64,
    payload_bytes: u64,
    identity_digest: CanonicalDigestId,
    seal: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct UnverifiedWalFrameV1Header {
    segment_id: u64,
    generation: u64,
    lsn_start: u64,
    lsn_end: u64,
    payload_bytes: u64,
    identity_digest: CanonicalDigestId,
    seal: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WalFrameV1Denial {
    WrongMagic,
    /// A retired pre-consolidation `WORTHWAL` frame; `found` is its own
    /// frame version field.
    UnsupportedStoreFormatVersion {
        found: u16,
        supported: u16,
    },
    UnsupportedVersion(u16),
    HeaderLengthMismatch(u16),
    InvalidSegmentIdentity,
    InvalidGeneration,
    InvalidLsnRange,
    EmptyPayload,
    PayloadLengthMismatch,
    ChecksumMismatch,
}

pub fn decode_wal_frame_v1_header(
    header: &[u8; WAL_FRAME_V1_HEADER_BYTES],
) -> Result<WalFrameV1Header, WalFrameV1Denial> {
    decode_unverified_wal_frame_v1_header(header)?.admit()
}

pub(super) fn decode_unverified_wal_frame_v1_header(
    header: &[u8; WAL_FRAME_V1_HEADER_BYTES],
) -> Result<UnverifiedWalFrameV1Header, WalFrameV1Denial> {
    admit_magic_prefix(header)?;
    let version = read_u16(header, 8);
    if version != WAL_FRAME_V1_VERSION {
        return Err(WalFrameV1Denial::UnsupportedVersion(version));
    }
    let header_bytes = read_u16(header, 10);
    if header_bytes as usize != WAL_FRAME_V1_HEADER_BYTES {
        return Err(WalFrameV1Denial::HeaderLengthMismatch(header_bytes));
    }
    Ok(UnverifiedWalFrameV1Header {
        segment_id: read_u64(header, 12),
        generation: read_u64(header, 20),
        lsn_start: read_u64(header, 28),
        lsn_end: read_u64(header, 36),
        payload_bytes: read_u64(header, 44),
        identity_digest: CanonicalDigestId::new(
            header[52..84].try_into().expect("fixed identity digest"),
        ),
        seal: u32::from_le_bytes(
            header[WAL_FRAME_V1_SEAL_OFFSET..]
                .try_into()
                .expect("fixed seal"),
        ),
    })
}

/// An interrupted header must be a prefix of the current envelope. Refuse
/// retired magic even when a full header did not survive.
pub(crate) fn admit_magic_prefix(bytes: &[u8]) -> Result<(), WalFrameV1Denial> {
    if bytes.starts_with(RETIRED_MAGIC) {
        let found = bytes.get(8..10).map_or(0, |version| {
            u16::from_le_bytes(version.try_into().expect("fixed version width"))
        });
        return Err(WalFrameV1Denial::UnsupportedStoreFormatVersion {
            found,
            supported: STORE_FORMAT_VERSION,
        });
    }
    if !MAGIC.starts_with(&bytes[..bytes.len().min(MAGIC.len())]) {
        return Err(WalFrameV1Denial::WrongMagic);
    }
    Ok(())
}

impl UnverifiedWalFrameV1Header {
    pub(super) fn admit(self) -> Result<WalFrameV1Header, WalFrameV1Denial> {
        if self.segment_id == 0 {
            return Err(WalFrameV1Denial::InvalidSegmentIdentity);
        }
        if self.generation == 0 {
            return Err(WalFrameV1Denial::InvalidGeneration);
        }
        let identity = WalSegmentIdentity::new(self.segment_id, self.generation)
            .expect("nonzero WAL segment coordinates form canonical identity");
        if self.lsn_start >= self.lsn_end {
            return Err(WalFrameV1Denial::InvalidLsnRange);
        }
        if self.payload_bytes == 0 {
            return Err(WalFrameV1Denial::EmptyPayload);
        }
        Ok(WalFrameV1Header {
            identity,
            lsn_start: self.lsn_start,
            lsn_end: self.lsn_end,
            payload_bytes: self.payload_bytes,
            identity_digest: CanonicalDigestId::new(*self.identity_digest.bytes()),
            seal: self.seal,
        })
    }

    pub(super) const fn payload_bytes(self) -> u64 {
        self.payload_bytes
    }

    pub(super) const fn seal(self) -> u32 {
        self.seal
    }
}

impl WalFrameV1Header {
    pub const fn identity(self) -> WalSegmentIdentity {
        self.identity
    }

    pub const fn segment_id(self) -> u64 {
        self.identity.segment().get()
    }

    pub const fn generation(self) -> u64 {
        self.identity.generation().get()
    }

    pub const fn lsn_start(self) -> u64 {
        self.lsn_start
    }

    pub const fn lsn_end(self) -> u64 {
        self.lsn_end
    }

    pub const fn payload_bytes(self) -> u64 {
        self.payload_bytes
    }

    pub const fn identity_digest(self) -> [u8; 32] {
        *self.identity_digest.bytes()
    }

    /// The CRC32C over every header byte before the seal, then the payload.
    pub const fn seal(self) -> u32 {
        self.seal
    }

    /// The exact header bytes these fields were decoded from or sealed into.
    pub fn encode(self) -> [u8; WAL_FRAME_V1_HEADER_BYTES] {
        let mut header = write_unsealed_header(
            self.segment_id(),
            self.generation(),
            self.lsn_start,
            self.lsn_end,
            self.identity_digest(),
            self.payload_bytes,
        );
        header[WAL_FRAME_V1_SEAL_OFFSET..].copy_from_slice(&self.seal.to_le_bytes());
        header
    }

    /// The frame's identity: SHA-256 of its sealed fixed-size header. The
    /// header carries every coordinate, the payload length and the seal over
    /// header and payload, so this names the whole frame while hashing no
    /// payload byte.
    pub fn frame_digest(self) -> [u8; 32] {
        sealed_header_digest(&self.encode())
    }
}

pub(super) fn sealed_header_digest(header: &[u8; WAL_FRAME_V1_HEADER_BYTES]) -> [u8; 32] {
    Sha256::digest(header).into()
}

/// Every header field stamped, with the seal still zero: the seal is the
/// last field, computed over these bytes and the payload.
pub(super) fn write_unsealed_header(
    segment_id: u64,
    generation: u64,
    lsn_start: u64,
    lsn_end: u64,
    identity_digest: [u8; 32],
    payload_bytes: u64,
) -> [u8; WAL_FRAME_V1_HEADER_BYTES] {
    let mut header = [0; WAL_FRAME_V1_HEADER_BYTES];
    header[..8].copy_from_slice(MAGIC);
    header[8..10].copy_from_slice(&WAL_FRAME_V1_VERSION.to_le_bytes());
    header[10..12].copy_from_slice(&(WAL_FRAME_V1_HEADER_BYTES as u16).to_le_bytes());
    header[12..20].copy_from_slice(&segment_id.to_le_bytes());
    header[20..28].copy_from_slice(&generation.to_le_bytes());
    header[28..36].copy_from_slice(&lsn_start.to_le_bytes());
    header[36..44].copy_from_slice(&lsn_end.to_le_bytes());
    header[44..52].copy_from_slice(&payload_bytes.to_le_bytes());
    header[52..84].copy_from_slice(&identity_digest);
    header
}

fn read_u16(bytes: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes(bytes[offset..offset + 2].try_into().expect("fixed field"))
}

fn read_u64(bytes: &[u8], offset: usize) -> u64 {
    u64::from_le_bytes(bytes[offset..offset + 8].try_into().expect("fixed field"))
}
