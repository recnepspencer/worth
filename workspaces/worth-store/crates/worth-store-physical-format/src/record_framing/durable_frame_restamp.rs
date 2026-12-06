//! Restamping a data frame's page LSN writes the bytes the verifying codec
//! stamp writes, reads no payload byte, and never makes a corrupted frame
//! verify (`specs/lean/crc32c_field_restamp`).
use super::crc32c::executed_rounds;
use super::durable_frame::{
    decode_data_frame_page_lsn, decode_frame, encode_data_frame_page_lsn, encode_frame,
    restamp_data_frame_page_lsn, DurableFrameDenial, DurableFrameKind, PhysicalPageLsn,
};
use crate::PhysicalRecordFormatDeclaration;

const LSNS: [u64; 6] = [0, 1, 0xff, 0x0123_4567_89ab_cdef, 1 << 63, u64::MAX];

fn frame(kind: DurableFrameKind, payload_bytes: usize, seed: u64) -> Vec<u8> {
    let format = PhysicalRecordFormatDeclaration::builder()
        .admit()
        .expect("canonical format");
    let mut state = seed | 1;
    let payload = (0..payload_bytes)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state as u8
        })
        .collect::<Vec<_>>();
    encode_frame(kind, format, seed, &payload)
}

fn codec_stamp(bytes: &[u8], kind: DurableFrameKind, lsn: u64) -> Vec<u8> {
    let mut stamped = bytes.to_vec();
    encode_data_frame_page_lsn(&mut stamped, kind, PhysicalPageLsn::new(lsn))
        .expect("the codec stamps a valid frame");
    stamped
}

#[test]
fn restamp_writes_the_codec_stamp_bytes_for_every_length_offset_and_lsn() {
    let lengths = (0..=67).chain([1000, 4048, 4049, 16336, 65488]);
    for kind in [DurableFrameKind::InlinePage, DurableFrameKind::Extent] {
        for payload_bytes in lengths.clone() {
            let genesis = frame(kind, payload_bytes, payload_bytes as u64 + 3);
            for from in LSNS {
                let submitted = codec_stamp(&genesis, kind, from);
                for to in LSNS {
                    let expected = codec_stamp(&submitted, kind, to);
                    for offset in [0, 1, 3, 7] {
                        let mut backing = vec![0xa5; offset + submitted.len()];
                        backing[offset..].copy_from_slice(&submitted);
                        restamp_data_frame_page_lsn(
                            &mut backing[offset..],
                            kind,
                            PhysicalPageLsn::new(to),
                        )
                        .expect("an admitted frame is restamped");
                        assert_eq!(
                            &backing[offset..],
                            expected.as_slice(),
                            "{kind:?} payload {payload_bytes} offset {offset}: {from:#x} -> {to:#x}"
                        );
                        assert_eq!(
                            decode_data_frame_page_lsn(&backing[offset..], kind),
                            Ok(PhysicalPageLsn::new(to))
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn restamp_work_is_constant_where_the_codec_stamp_scales_with_the_frame() {
    let kind = DurableFrameKind::InlinePage;
    let mut work = Vec::new();
    for payload_bytes in [1_600 - 48, 16_000 - 48] {
        let submitted = frame(kind, payload_bytes, 11);
        let mut restamped = submitted.clone();
        let before = executed_rounds();
        restamp_data_frame_page_lsn(&mut restamped, kind, PhysicalPageLsn::new(9)).unwrap();
        let after = executed_rounds();
        let restamp = (after.0 - before.0, after.1 - before.1);

        let mut stamped = submitted;
        let before = executed_rounds();
        encode_data_frame_page_lsn(&mut stamped, kind, PhysicalPageLsn::new(9)).unwrap();
        let codec = executed_rounds().0 - before.0;

        assert_eq!(restamped, stamped);
        assert_eq!(
            restamp,
            (0, 8),
            "eight byte rounds over the field, no word round"
        );
        work.push(codec);
    }
    assert!(
        work[1] >= 9 * work[0],
        "ten times the frame costs the codec stamp about ten times the rounds: {work:?}"
    );
}

#[test]
fn restamp_never_makes_a_corrupted_frame_verify() {
    let kind = DurableFrameKind::Extent;
    let valid = frame(kind, 4048, 5);
    for corrupt in [48, 2048, valid.len() - 1, 44, 47, 36, 30] {
        let mut bytes = valid.clone();
        bytes[corrupt] ^= 0x04;
        for to in LSNS {
            let mut restamped = bytes.clone();
            restamp_data_frame_page_lsn(&mut restamped, kind, PhysicalPageLsn::new(to))
                .expect("the envelope is intact");
            assert!(
                matches!(
                    decode_frame(&restamped, kind),
                    Err(DurableFrameDenial::IntegrityMismatch)
                ),
                "byte {corrupt} corrupted, restamped to {to:#x}"
            );
        }
    }
}

#[test]
fn restamp_refuses_a_broken_envelope_and_writes_nothing() {
    let kind = DurableFrameKind::InlinePage;
    let valid = frame(kind, 64, 7);
    let mut wrong_magic = valid.clone();
    wrong_magic[0] ^= 1;
    let mut wrong_kind = valid.clone();
    wrong_kind[8] = DurableFrameKind::Extent as u8;
    let mut short_payload = valid.clone();
    short_payload[24] ^= 1;
    for (mut bytes, expected_kind, denial) in [
        (valid[..47].to_vec(), kind, DurableFrameDenial::Truncated),
        (wrong_magic, kind, DurableFrameDenial::WrongMagic),
        (
            wrong_kind,
            kind,
            DurableFrameDenial::IllegalKind(DurableFrameKind::Extent as u8),
        ),
        (short_payload, kind, DurableFrameDenial::LengthMismatch),
        (
            valid.clone(),
            DurableFrameKind::RootManifest,
            DurableFrameDenial::IllegalKind(DurableFrameKind::RootManifest as u8),
        ),
    ] {
        let submitted = bytes.clone();
        assert_eq!(
            restamp_data_frame_page_lsn(&mut bytes, expected_kind, PhysicalPageLsn::new(3)),
            Err(denial)
        );
        assert_eq!(bytes, submitted, "a refused restamp writes nothing");
    }
}
