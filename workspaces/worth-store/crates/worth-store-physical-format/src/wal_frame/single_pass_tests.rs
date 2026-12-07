//! `WRSTWAL1` golden vector, single CRC32C pass, corruption refusal and the
//! Law 21 refusal of the retired `WORTHWAL` envelope.
use super::{
    decode_bounded_wal_frame_v1, decode_wal_frame_v1_header, encode_admitted_wal_frame_v1,
    encode_wal_frame_v1, WalFrameV1BoundedDecodeDenial, WalFrameV1Denial, WalFrameV1EncodeRequest,
    WAL_FRAME_V1_HEADER_BYTES,
};
use crate::record_framing::crc32c::executed_rounds;
use crate::STORE_FORMAT_VERSION;

/// Segment 1, generation 2, LSN 3..4, declared identity `c9-wal-v1-golden`,
/// payload `10 20 30`. Computed by an independent encoder.
const GOLDEN: &str = "5752535457414c310100580001000000000000000200000000000000\
030000000000000004000000000000000300000000000000\
d675c4a7b3dc55cebb3c413a084473b6e80a549d48106af3439bbdf5c76eb576\
1ff77112102030";
/// SHA-256 of the golden frame's 88-byte sealed header.
const GOLDEN_FRAME_DIGEST: &str =
    "7382f7b23018076c08638b6a70486ec1893f410fe6a5212a6144296c5172d764";

fn hex(text: &str) -> Vec<u8> {
    text.as_bytes()
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
        .collect()
}

fn golden_request() -> WalFrameV1EncodeRequest<'static> {
    WalFrameV1EncodeRequest::new(1, 2, 3, 4, b"c9-wal-v1-golden", &[0x10, 0x20, 0x30]).unwrap()
}

fn frame(payload: &[u8]) -> Vec<u8> {
    encode_wal_frame_v1(WalFrameV1EncodeRequest::new(9, 4, 70, 73, b"member", payload).unwrap())
}

/// Rounds of one CRC32C pass over the 84 header bytes before the seal and
/// then the payload: eight-byte rounds, then trailing single-byte rounds.
fn one_pass_rounds(payload_bytes: usize) -> (u64, u64) {
    (
        (84 / 8 + payload_bytes / 8) as u64,
        (84 % 8 + payload_bytes % 8) as u64,
    )
}

fn rounds_during(run: impl FnOnce()) -> (u64, u64) {
    let before = executed_rounds();
    run();
    let after = executed_rounds();
    (after.0 - before.0, after.1 - before.1)
}

#[test]
fn the_golden_frame_is_byte_exact_and_its_identity_is_its_sealed_header() {
    let golden = hex(GOLDEN);
    assert_eq!(golden.len(), WAL_FRAME_V1_HEADER_BYTES + 3);
    assert_eq!(encode_wal_frame_v1(golden_request()), golden);
    let encoded = encode_admitted_wal_frame_v1(golden_request());
    assert_eq!(encoded.bytes(), golden.as_slice());
    assert_eq!(encoded.header().seal(), 0x1271_f71f);
    assert_eq!(encoded.frame_digest().to_vec(), hex(GOLDEN_FRAME_DIGEST));
    let decoded = decode_bounded_wal_frame_v1(&golden).unwrap();
    assert_eq!(decoded.header(), encoded.header());
    assert_eq!(decoded.payload(), &[0x10, 0x20, 0x30]);
    assert_eq!(decoded.frame_digest(), encoded.frame_digest());
}

#[test]
fn encode_and_decode_each_make_exactly_one_crc32c_pass_over_header_and_payload() {
    for payload_bytes in [1, 7, 8, 4_099, 64 * 1024 + 5] {
        let payload = vec![0x5a; payload_bytes];
        let request = WalFrameV1EncodeRequest::new(9, 4, 70, 73, b"member", &payload).unwrap();
        let mut bytes = Vec::new();
        assert_eq!(
            rounds_during(|| bytes = encode_wal_frame_v1(request)),
            one_pass_rounds(payload_bytes),
            "encode of {payload_bytes} payload bytes"
        );
        assert_eq!(
            rounds_during(|| assert!(decode_bounded_wal_frame_v1(&bytes).is_ok())),
            one_pass_rounds(payload_bytes),
            "decode of {payload_bytes} payload bytes"
        );
    }
}

#[cfg(feature = "certification-test-authority")]
#[test]
fn a_frame_decode_is_one_crc32c_invocation() {
    let bytes = frame(&[3; 9_000]);
    let before = crate::certification_crc32c_invocations();
    decode_bounded_wal_frame_v1(&bytes).unwrap();
    assert_eq!(crate::certification_crc32c_invocations() - before, 1);
}

#[test]
fn named_corruptions_are_refused_with_typed_denials() {
    let valid = frame(&[0x33; 512]);
    let flip = |offset: usize| {
        let mut bytes = valid.clone();
        bytes[offset] ^= 0x01;
        decode_bounded_wal_frame_v1(&bytes).unwrap_err()
    };
    assert_eq!(
        flip(0),
        WalFrameV1BoundedDecodeDenial::Header(WalFrameV1Denial::WrongMagic)
    );
    assert!(matches!(
        flip(30),
        WalFrameV1BoundedDecodeDenial::SealMismatch { .. }
    ));
    assert!(matches!(
        flip(WAL_FRAME_V1_HEADER_BYTES + 256),
        WalFrameV1BoundedDecodeDenial::SealMismatch { .. }
    ));
    assert!(matches!(
        flip(85),
        WalFrameV1BoundedDecodeDenial::SealMismatch { .. }
    ));
    assert_eq!(
        decode_bounded_wal_frame_v1(&valid[..valid.len() - 1]).unwrap_err(),
        WalFrameV1BoundedDecodeDenial::FrameLengthMismatch {
            declared: valid.len() as u64,
            observed: valid.len() as u64 - 1,
        }
    );
    let mut extended = valid.clone();
    extended.push(0);
    assert!(matches!(
        decode_bounded_wal_frame_v1(&extended),
        Err(WalFrameV1BoundedDecodeDenial::FrameLengthMismatch { .. })
    ));
    assert_eq!(
        decode_bounded_wal_frame_v1(&valid[..WAL_FRAME_V1_HEADER_BYTES - 1]).unwrap_err(),
        WalFrameV1BoundedDecodeDenial::TruncatedHeader
    );
}

#[test]
fn every_single_bit_flip_of_a_frame_is_refused() {
    let valid = frame(&[0x10, 0x20, 0x30, 0x40, 0x50, 0x60, 0x70, 0x80, 0x90]);
    for offset in 0..valid.len() {
        for bit in 0..8 {
            let mut bytes = valid.clone();
            bytes[offset] ^= 1 << bit;
            assert!(
                decode_bounded_wal_frame_v1(&bytes).is_err(),
                "flip at byte {offset} bit {bit} must be refused"
            );
        }
    }
}

#[test]
fn a_retired_worthwal_frame_is_an_unsupported_store_format_and_stays_unwritten() {
    let mut retired = hex(GOLDEN);
    retired[..8].copy_from_slice(b"WORTHWAL");
    let before = retired.clone();
    let refusal = WalFrameV1Denial::UnsupportedStoreFormatVersion {
        found: 1,
        supported: STORE_FORMAT_VERSION,
    };
    assert_eq!(
        decode_bounded_wal_frame_v1(&retired).unwrap_err(),
        WalFrameV1BoundedDecodeDenial::Header(refusal)
    );
    let header: &[u8; WAL_FRAME_V1_HEADER_BYTES] =
        retired[..WAL_FRAME_V1_HEADER_BYTES].try_into().unwrap();
    assert_eq!(decode_wal_frame_v1_header(header), Err(refusal));
    assert_eq!(retired, before, "refusal writes no byte");
}
