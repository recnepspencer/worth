//! A durable frame is sealed by exactly one checksum pass after its last
//! header field is final, every byte it covers is checked, and a retired
//! pre-consolidation frame is refused as an unsupported store format with
//! its bytes untouched.
use super::super::crc32c::{checksum, executed_rounds};
use super::{
    decode_frame, durable_frame_seal, encode_data_frame_page_lsn, encode_frame,
    encode_frame_schema, initialize_frame, seal_frame, DurableFrameDenial, DurableFrameKind,
    PhysicalPageLsn, FRAME_SCHEMA, SELECTED_ROUTE_SCHEMA, STORE_FORMAT_VERSION,
};
use crate::PhysicalRecordFormatDeclaration;

fn format() -> PhysicalRecordFormatDeclaration {
    PhysicalRecordFormatDeclaration::builder()
        .admit()
        .expect("canonical format")
}

fn payload(bytes: usize) -> Vec<u8> {
    (0..bytes).map(|index| (index * 37 + 11) as u8).collect()
}

/// The rounds one pass over `header[..44] ‖ payload` executes.
fn one_pass(payload_bytes: usize) -> (u64, u64) {
    (
        5 + (payload_bytes / 8) as u64,
        4 + (payload_bytes % 8) as u64,
    )
}

fn rounds_of(run: impl FnOnce()) -> (u64, u64) {
    let before = executed_rounds();
    run();
    let after = executed_rounds();
    (after.0 - before.0, after.1 - before.1)
}

#[test]
fn a_schema_frame_is_sealed_in_one_pass_with_its_schema_final() {
    for payload_bytes in [1, 8, 61, 4096] {
        let payload = payload(payload_bytes);
        let mut bytes = Vec::new();
        let rounds = rounds_of(|| {
            bytes = encode_frame_schema(
                DurableFrameKind::RootRoutingBlock,
                format(),
                7,
                &payload,
                SELECTED_ROUTE_SCHEMA,
            );
        });
        assert_eq!(rounds, one_pass(payload_bytes), "{payload_bytes} bytes");
        assert_eq!(bytes[9], SELECTED_ROUTE_SCHEMA);
        let (_, frame) = decode_frame(&bytes, DurableFrameKind::RootRoutingBlock).unwrap();
        assert_eq!(frame.schema, SELECTED_ROUTE_SCHEMA);
        assert_eq!(frame.payload, payload.as_slice());
    }
}

#[test]
fn an_initialized_frame_is_sealed_once_by_its_encoder() {
    let rounds = rounds_of(|| {
        let mut bytes = initialize_frame(DurableFrameKind::Extent, format(), 3, 100);
        bytes[60] = 9;
        seal_frame(&mut bytes, DurableFrameKind::Extent, format(), 3);
        assert!(decode_frame(&bytes, DurableFrameKind::Extent).is_ok());
    });
    let decode = one_pass(100);
    assert_eq!(
        rounds,
        (2 * decode.0, 2 * decode.1),
        "one seal and one decode"
    );
}

#[test]
fn the_stored_seal_is_the_frame_checksum_of_header_and_payload() {
    let bytes = encode_frame(DurableFrameKind::RootSelector, format(), 2, &payload(77));
    assert_eq!(
        durable_frame_seal(&bytes),
        Some(checksum(&[&bytes[..44], &bytes[48..]]))
    );
    assert_eq!(durable_frame_seal(&bytes[..43]), None);
}

#[test]
fn every_covered_bit_flip_and_every_truncation_is_refused() {
    let bytes = encode_frame(DurableFrameKind::Extent, format(), 5, &payload(24));
    for byte in 0..bytes.len() {
        for bit in 0..8 {
            let mut damaged = bytes.clone();
            damaged[byte] ^= 1 << bit;
            assert!(
                decode_frame(&damaged, DurableFrameKind::Extent).is_err(),
                "byte {byte} bit {bit}"
            );
        }
    }
    for length in 0..bytes.len() {
        assert!(decode_frame(&bytes[..length], DurableFrameKind::Extent).is_err());
    }
}

#[test]
fn a_retired_pre_consolidation_frame_is_refused_unmodified() {
    let mut retired = encode_frame(DurableFrameKind::RootManifest, format(), 4, &payload(32));
    retired[..8].copy_from_slice(b"WRC5FRM\0");
    retired[9] = 12;
    let before = retired.clone();
    assert!(matches!(
        decode_frame(&retired, DurableFrameKind::RootManifest),
        Err(DurableFrameDenial::UnsupportedStoreFormatVersion {
            found: 12,
            supported: STORE_FORMAT_VERSION,
        })
    ));
    assert_eq!(retired, before);

    let mut retired_data = encode_frame(DurableFrameKind::Extent, format(), 4, &payload(32));
    retired_data[..8].copy_from_slice(b"WRC5FRM\0");
    let before = retired_data.clone();
    assert_eq!(
        encode_data_frame_page_lsn(
            &mut retired_data,
            DurableFrameKind::Extent,
            PhysicalPageLsn::new(3)
        ),
        Err(DurableFrameDenial::UnsupportedStoreFormatVersion {
            found: FRAME_SCHEMA,
            supported: STORE_FORMAT_VERSION,
        })
    );
    assert_eq!(retired_data, before, "a refused stamp writes no byte");
}

#[test]
fn only_the_current_envelope_schemas_are_recognized() {
    for schema in [0, 1, 3, 4, 5, 6, 7, 9, 10, 12, u8::MAX] {
        assert!(!DurableFrameKind::RootManifest.supports_envelope_schema(schema));
    }
    assert!(DurableFrameKind::RootManifest.supports_envelope_schema(FRAME_SCHEMA));
    assert!(DurableFrameKind::RootRoutingBlock.supports_envelope_schema(SELECTED_ROUTE_SCHEMA));
}
