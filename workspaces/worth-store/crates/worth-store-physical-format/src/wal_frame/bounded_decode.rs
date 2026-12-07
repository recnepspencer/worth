use super::header::decode_unverified_wal_frame_v1_header;
use super::seal::wal_frame_v1_seal;
use super::{WalFrameV1Denial, WalFrameV1Header, WAL_FRAME_V1_HEADER_BYTES};

/// One exact, seal-admitted WAL v1 frame borrowed from bounded bytes.
///
/// Segment identity and LSN fields become observable only after the framing
/// relation and the one CRC32C seal over header and payload have passed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BoundedWalFrameV1<'frame> {
    header: WalFrameV1Header,
    payload: &'frame [u8],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WalFrameV1BoundedDecodeDenial {
    TruncatedHeader,
    Header(WalFrameV1Denial),
    FrameLengthOverflow,
    FrameLengthMismatch { declared: u64, observed: u64 },
    SealMismatch { stored: u32, calculated: u32 },
}

/// Decodes exactly one frame. Checks run in order: magic (a retired envelope
/// is refused as an unsupported store format), version, header length,
/// exact frame length, the seal, then the descriptive fields.
pub fn decode_bounded_wal_frame_v1(
    bytes: &[u8],
) -> Result<BoundedWalFrameV1<'_>, WalFrameV1BoundedDecodeDenial> {
    let header_bytes: &[u8; WAL_FRAME_V1_HEADER_BYTES] = bytes
        .get(..WAL_FRAME_V1_HEADER_BYTES)
        .and_then(|header| header.try_into().ok())
        .ok_or(WalFrameV1BoundedDecodeDenial::TruncatedHeader)?;
    let unverified = decode_unverified_wal_frame_v1_header(header_bytes)
        .map_err(WalFrameV1BoundedDecodeDenial::Header)?;
    let declared_frame_bytes = (WAL_FRAME_V1_HEADER_BYTES as u64)
        .checked_add(unverified.payload_bytes())
        .ok_or(WalFrameV1BoundedDecodeDenial::FrameLengthOverflow)?;
    let observed_frame_bytes = bytes.len() as u64;
    if declared_frame_bytes != observed_frame_bytes {
        return Err(WalFrameV1BoundedDecodeDenial::FrameLengthMismatch {
            declared: declared_frame_bytes,
            observed: observed_frame_bytes,
        });
    }

    let payload = &bytes[WAL_FRAME_V1_HEADER_BYTES..];
    let calculated = wal_frame_v1_seal(header_bytes, payload);
    if calculated != unverified.seal() {
        return Err(WalFrameV1BoundedDecodeDenial::SealMismatch {
            stored: unverified.seal(),
            calculated,
        });
    }

    let header = unverified
        .admit()
        .map_err(WalFrameV1BoundedDecodeDenial::Header)?;
    Ok(BoundedWalFrameV1 { header, payload })
}

impl<'frame> BoundedWalFrameV1<'frame> {
    pub const fn header(self) -> WalFrameV1Header {
        self.header
    }

    pub const fn payload(self) -> &'frame [u8] {
        self.payload
    }

    /// The frame's identity, `WalFrameV1Header::frame_digest`.
    pub fn frame_digest(self) -> [u8; 32] {
        self.header.frame_digest()
    }
}
