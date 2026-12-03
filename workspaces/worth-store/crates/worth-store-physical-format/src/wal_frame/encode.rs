use sha2::{Digest, Sha256};

use super::header::write_header;
use super::{
    decode_wal_frame_v1_header, wal_frame_v1_declared_identity_digest, WalFrameV1Denial,
    WalFrameV1Header, WalSegmentIdentity, WAL_FRAME_V1_FOOTER_BYTES, WAL_FRAME_V1_HEADER_BYTES,
};

/// Descriptive request for canonical WAL v1 byte construction.
pub struct WalFrameV1EncodeRequest<'a> {
    identity: WalSegmentIdentity,
    lsn_start: u64,
    lsn_end: u64,
    declared_identity: &'a [u8],
    payload: &'a [u8],
}

impl<'a> WalFrameV1EncodeRequest<'a> {
    pub const fn new(
        segment_id: u64,
        generation: u64,
        lsn_start: u64,
        lsn_end: u64,
        declared_identity: &'a [u8],
        payload: &'a [u8],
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
        if payload.is_empty() {
            return Err(WalFrameV1Denial::EmptyPayload);
        }
        Ok(Self {
            identity,
            lsn_start,
            lsn_end,
            declared_identity,
            payload,
        })
    }

    pub const fn from_segment_identity(
        identity: WalSegmentIdentity,
        lsn_start: u64,
        lsn_end: u64,
        declared_identity: &'a [u8],
        payload: &'a [u8],
    ) -> Result<Self, WalFrameV1Denial> {
        Self::new(
            identity.segment().get(),
            identity.generation().get(),
            lsn_start,
            lsn_end,
            declared_identity,
            payload,
        )
    }
}

/// One canonical WAL v1 frame with the header and whole-frame digest its
/// encoder established while writing it. Only the encoder constructs one, so
/// the header and digest describe exactly these bytes without a re-decode.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EncodedWalFrameV1 {
    bytes: Vec<u8>,
    header: WalFrameV1Header,
    frame_digest: [u8; 32],
}

impl EncodedWalFrameV1 {
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    pub fn into_bytes(self) -> Vec<u8> {
        self.bytes
    }

    /// The checksum-consistent header these bytes carry.
    pub const fn header(&self) -> WalFrameV1Header {
        self.header
    }

    /// SHA-256 of the complete frame, footer included.
    pub const fn frame_digest(&self) -> [u8; 32] {
        self.frame_digest
    }
}

pub fn encode_wal_frame_v1(request: WalFrameV1EncodeRequest<'_>) -> Vec<u8> {
    encode_admitted_wal_frame_v1(request).into_bytes()
}

/// Encodes one frame in one pass over header and payload: the footer is the
/// digest of `header ‖ payload`, and the whole-frame digest continues that
/// same state over the footer.
pub fn encode_admitted_wal_frame_v1(request: WalFrameV1EncodeRequest<'_>) -> EncodedWalFrameV1 {
    let identity_digest = wal_frame_v1_declared_identity_digest(request.declared_identity);
    let payload_digest = Sha256::digest(request.payload).into();
    let header_bytes = write_header(
        request.identity.segment().get(),
        request.identity.generation().get(),
        request.lsn_start,
        request.lsn_end,
        identity_digest,
        payload_digest,
        request.payload.len(),
    );
    let mut frame = Vec::with_capacity(
        WAL_FRAME_V1_HEADER_BYTES + request.payload.len() + WAL_FRAME_V1_FOOTER_BYTES,
    );
    frame.extend_from_slice(&header_bytes);
    frame.extend_from_slice(request.payload);
    let mut digest = Sha256::new();
    digest.update(&frame);
    let footer: [u8; WAL_FRAME_V1_FOOTER_BYTES] = digest.clone().finalize().into();
    frame.extend_from_slice(&footer);
    digest.update(footer);
    let header = decode_wal_frame_v1_header(&header_bytes)
        .expect("an admitted encode request writes an admissible header");
    EncodedWalFrameV1 {
        bytes: frame,
        header,
        frame_digest: digest.finalize().into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wal_frame::decode_bounded_wal_frame_v1;

    #[test]
    fn admitted_header_and_frame_digest_match_the_bounded_decode_of_the_bytes() {
        let request = WalFrameV1EncodeRequest::new(3, 2, 40, 43, b"member", &[7; 5000]).unwrap();
        let encoded = encode_admitted_wal_frame_v1(request);
        let decoded = decode_bounded_wal_frame_v1(encoded.bytes()).unwrap();
        assert_eq!(encoded.header(), decoded.header());
        assert_eq!(
            encoded.frame_digest(),
            <[u8; 32]>::from(Sha256::digest(encoded.bytes()))
        );
    }
}
