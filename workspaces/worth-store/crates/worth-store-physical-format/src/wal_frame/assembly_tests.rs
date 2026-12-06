//! Frame assembly writes exactly the bytes, header and digest of the
//! copy-then-hash encoder it replaced, and refuses what that encoder refused.
use sha2::{Digest, Sha256};

use super::super::header::write_header;
use super::*;
use crate::wal_frame::{
    decode_bounded_wal_frame_v1, encode_wal_frame_v1, WalFrameV1BoundedDecodeDenial,
    WalFrameV1EncodeRequest,
};

/// The encoder before assembly: hash the payload, copy header and payload
/// into a fresh frame, then append the digest of that frame.
fn copying_reference(coordinates: [u64; 4], identity: &[u8], payload: &[u8]) -> Vec<u8> {
    let [segment, generation, start, end] = coordinates;
    let header = write_header(
        segment,
        generation,
        start,
        end,
        Sha256::digest(identity).into(),
        Sha256::digest(payload).into(),
        payload.len(),
    );
    let mut frame = header.to_vec();
    frame.extend_from_slice(payload);
    let footer = Sha256::digest(&frame);
    frame.extend_from_slice(&footer);
    frame
}

fn payload(length: usize, seed: u8) -> Vec<u8> {
    (0..length)
        .map(|index| (index as u8).wrapping_mul(31).wrapping_add(seed))
        .collect()
}

fn assembled(coordinates: [u64; 4], identity: &[u8], payload: &[u8]) -> EncodedWalFrameV1 {
    let [segment, generation, start, end] = coordinates;
    let mut buffer = Vec::new();
    let mut assembly = WalFrameV1Assembly::begin(&mut buffer);
    assembly.payload_writer().extend_from_slice(payload);
    assembly
        .seal(
            WalFrameV1Coordinates::new(segment, generation, start, end).unwrap(),
            identity,
        )
        .unwrap()
        .share()
}

#[test]
fn assembled_frames_equal_the_copying_encoder_byte_for_byte() {
    for (length, coordinates) in [
        (1, [1, 1, 0, 1]),
        (63, [7, 3, 11, 13]),
        (5_000, [2, 9, 40, 43]),
        (13_640, [u64::MAX, u64::MAX, u64::MAX - 2, u64::MAX]),
        (64 * 1024 + 5, [5, 1, 100, 110]),
    ] {
        let bytes = payload(length, length as u8);
        let identity = format!("group-{length}-member");
        let reference = copying_reference(coordinates, identity.as_bytes(), &bytes);
        let frame = assembled(coordinates, identity.as_bytes(), &bytes);
        assert_eq!(frame.bytes(), reference.as_slice(), "payload {length}");
        let decoded = decode_bounded_wal_frame_v1(&reference).unwrap();
        assert_eq!(frame.header(), decoded.header());
        assert_eq!(
            frame.frame_digest(),
            <[u8; 32]>::from(Sha256::digest(&reference))
        );
        let [segment, generation, start, end] = coordinates;
        let request = WalFrameV1EncodeRequest::new(
            segment,
            generation,
            start,
            end,
            identity.as_bytes(),
            &bytes,
        )
        .unwrap();
        assert_eq!(encode_wal_frame_v1(request), reference);
    }
}

#[test]
fn a_payload_after_earlier_bytes_in_the_writer_slot_is_hashed_in_place() {
    // A writer may stage a fixed prefix and backpatch it after the body, as
    // the member payload prefix does; only the final bytes are hashed.
    let body = payload(9_000, 4);
    let mut buffer = Vec::new();
    let mut assembly = WalFrameV1Assembly::begin(&mut buffer);
    let writer = assembly.payload_writer();
    let prefix_at = writer.len();
    writer.extend_from_slice(&[0; 8]);
    writer.extend_from_slice(&body);
    writer[prefix_at..prefix_at + 8].copy_from_slice(&(body.len() as u64).to_le_bytes());
    let sealed = assembly
        .seal(WalFrameV1Coordinates::new(4, 4, 8, 9).unwrap(), b"m")
        .unwrap();
    let mut expected = (body.len() as u64).to_le_bytes().to_vec();
    expected.extend_from_slice(&body);
    assert_eq!(
        sealed.bytes(),
        copying_reference([4, 4, 8, 9], b"m", &expected)
    );
}

#[test]
fn sharing_copies_the_frame_once_and_every_handle_reads_that_copy() {
    for length in [1_000, 10_000] {
        let bytes = payload(length, 2);
        let frame = assembled([3, 3, 1, 2], b"identity", &bytes);
        let first = frame.clone();
        let second = frame.clone();
        assert_eq!(first.bytes().as_ptr(), second.bytes().as_ptr());
        assert_eq!(
            first.bytes().as_ptr(),
            frame.bytes().as_ptr(),
            "payload {length}"
        );
        assert_eq!(first.frame_digest(), frame.frame_digest());
        assert_eq!(
            first.bytes().len(),
            WAL_FRAME_V1_HEADER_BYTES + length + WAL_FRAME_V1_FOOTER_BYTES
        );
    }
}

#[test]
fn an_empty_or_cut_payload_is_refused_like_the_encoder_refuses_it() {
    let coordinates = WalFrameV1Coordinates::new(1, 1, 1, 2).unwrap();
    let mut empty = Vec::new();
    let refused = WalFrameV1Assembly::begin(&mut empty).seal(coordinates, b"m");
    assert_eq!(refused.err(), Some(WalFrameV1Denial::EmptyPayload));
    assert_eq!(
        WalFrameV1EncodeRequest::new(1, 1, 1, 2, b"m", &[]).err(),
        Some(WalFrameV1Denial::EmptyPayload)
    );
    let mut cut = Vec::new();
    let mut assembly = WalFrameV1Assembly::begin(&mut cut);
    assembly
        .payload_writer()
        .truncate(WAL_FRAME_V1_HEADER_BYTES - 1);
    assert_eq!(
        assembly.seal(coordinates, b"m").err(),
        Some(WalFrameV1Denial::EmptyPayload)
    );
}

#[test]
fn coordinates_refuse_what_the_encode_request_refuses_in_the_same_order() {
    for (fields, denial) in [
        ([0, 0, 2, 1], WalFrameV1Denial::InvalidSegmentIdentity),
        ([1, 0, 2, 1], WalFrameV1Denial::InvalidGeneration),
        ([1, 1, 2, 2], WalFrameV1Denial::InvalidLsnRange),
        ([1, 1, 3, 2], WalFrameV1Denial::InvalidLsnRange),
    ] {
        let [segment, generation, start, end] = fields;
        assert_eq!(
            WalFrameV1Coordinates::new(segment, generation, start, end).err(),
            Some(denial)
        );
        assert_eq!(
            WalFrameV1EncodeRequest::new(segment, generation, start, end, b"m", b"p").err(),
            Some(denial)
        );
    }
}

#[test]
fn a_corrupted_or_truncated_assembled_frame_still_fails_decode() {
    let frame = assembled([6, 2, 30, 31], b"member", &payload(4_096, 9));
    let mut flipped = frame.bytes().to_vec();
    flipped[WAL_FRAME_V1_HEADER_BYTES + 100] ^= 0x40;
    assert!(matches!(
        decode_bounded_wal_frame_v1(&flipped),
        Err(WalFrameV1BoundedDecodeDenial::ChecksumMismatch(_))
    ));
    let truncated = &frame.bytes()[..frame.bytes().len() - 1];
    assert!(decode_bounded_wal_frame_v1(truncated).is_err());
}
