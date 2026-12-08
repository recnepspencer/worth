#[allow(unused_imports)]
use crate::format_vectors::wal_frame_v1_golden::*;

#[test]
fn bounded_decode_withholds_fields_when_the_seal_does_not_cover_the_bytes() {
    let mut payload_damaged = literal(FRAME_HEX);
    payload_damaged[WAL_FRAME_V1_HEADER_BYTES] ^= 1;
    let denial = decode_bounded_wal_frame_v1(&payload_damaged).unwrap_err();
    let WalFrameV1BoundedDecodeDenial::SealMismatch { stored, calculated } = denial else {
        panic!("covered payload mutation must fail seal admission");
    };
    assert_eq!(stored, SEAL);
    assert_ne!(calculated, SEAL);

    let complete = literal(FRAME_HEX);
    let truncated = &complete[..90];
    assert!(matches!(
        decode_bounded_wal_frame_v1(truncated),
        Err(WalFrameV1BoundedDecodeDenial::FrameLengthMismatch {
            declared: 91,
            observed: 90,
        })
    ));
}
