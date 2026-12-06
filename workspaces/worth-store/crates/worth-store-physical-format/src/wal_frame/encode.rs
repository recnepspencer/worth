use std::sync::Arc;

use super::assembly::{WalFrameV1Assembly, WalFrameV1Coordinates};
use super::{
    WalFrameV1Denial, WalFrameV1Header, WalSegmentIdentity, WAL_FRAME_V1_FOOTER_BYTES,
    WAL_FRAME_V1_HEADER_BYTES,
};

/// Descriptive request for canonical WAL v1 byte construction.
pub struct WalFrameV1EncodeRequest<'a> {
    coordinates: WalFrameV1Coordinates,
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
        let coordinates =
            match WalFrameV1Coordinates::new(segment_id, generation, lsn_start, lsn_end) {
                Ok(coordinates) => coordinates,
                Err(denial) => return Err(denial),
            };
        if payload.is_empty() {
            return Err(WalFrameV1Denial::EmptyPayload);
        }
        Ok(Self {
            coordinates,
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
/// The bytes are one immutable allocation: every reader, including the
/// effect that writes them, shares it instead of copying the frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EncodedWalFrameV1 {
    bytes: Arc<[u8]>,
    header: WalFrameV1Header,
    frame_digest: [u8; 32],
}

impl EncodedWalFrameV1 {
    pub(super) const fn from_sealed(
        bytes: Arc<[u8]>,
        header: WalFrameV1Header,
        frame_digest: [u8; 32],
    ) -> Self {
        Self {
            bytes,
            header,
            frame_digest,
        }
    }

    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// Another handle on the same frame allocation.
    pub fn shared_bytes(&self) -> Arc<[u8]> {
        Arc::clone(&self.bytes)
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
    let mut frame = frame_buffer(request.payload.len());
    assemble(&mut frame, &request);
    frame
}

/// Encodes one frame in one pass over header and payload: the footer is the
/// digest of `header ‖ payload`, and the whole-frame digest continues that
/// same state over the footer.
pub fn encode_admitted_wal_frame_v1(request: WalFrameV1EncodeRequest<'_>) -> EncodedWalFrameV1 {
    let mut frame = frame_buffer(request.payload.len());
    assemble(&mut frame, &request).share()
}

fn frame_buffer(payload_bytes: usize) -> Vec<u8> {
    Vec::with_capacity(WAL_FRAME_V1_HEADER_BYTES + payload_bytes + WAL_FRAME_V1_FOOTER_BYTES)
}

fn assemble<'b>(
    frame: &'b mut Vec<u8>,
    request: &WalFrameV1EncodeRequest<'_>,
) -> super::SealedWalFrameV1<'b> {
    let mut assembly = WalFrameV1Assembly::begin(frame);
    assembly.payload_writer().extend_from_slice(request.payload);
    assembly
        .seal(request.coordinates, request.declared_identity)
        .expect("an admitted encode request carries a nonempty payload")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wal_frame::decode_bounded_wal_frame_v1;
    use sha2::{Digest, Sha256};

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
