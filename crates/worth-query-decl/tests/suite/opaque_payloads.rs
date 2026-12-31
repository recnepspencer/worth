//! `#[worth(opaque(..))]` newtypes over raw bytes: a namespaced payload
//! bounded to its declared `max_bytes` on encode and on decode, before
//! anything is reserved for it, with its declared layout carried by its
//! fingerprint and by the schema descriptor of a field holding it.

use worth_query_decl::lowering::{
    decode_admitted, encode_column, DecodeBudget, ValueError, WorthEntity, MAX_COLUMN_BYTES,
};
use worth_query_decl::{
    lowering::decode_atomic, lowering::encode_atomic, lowering::ColumnWriter,
    lowering::OpaqueLayout, Error, WorthBinaryValue, WorthEntity,
};

/// A calendar invitation exactly as the remote calendar sent it.
#[derive(Clone, Debug, PartialEq, WorthBinaryValue)]
#[worth(name = "acme.ics", opaque(layout = 1, max_bytes = 16))]
pub struct RawIcs(pub Vec<u8>);

/// The same namespace with a larger bound: another payload type.
#[derive(Clone, Debug, PartialEq, WorthBinaryValue)]
#[worth(name = "acme.ics", opaque(layout = 1, max_bytes = 32))]
pub struct WideIcs(pub Vec<u8>);

/// The same bound at a later layout: another payload type.
#[derive(Clone, Debug, PartialEq, WorthBinaryValue)]
#[worth(name = "acme.ics", opaque(layout = 2, max_bytes = 16))]
pub struct RawIcsV2(pub Vec<u8>);

#[derive(Clone, Debug, PartialEq, WorthBinaryValue)]
#[worth(name = "acme.attachment")]
pub struct Attachment {
    pub payload: RawIcs,
    pub sequence: u32,
}

#[derive(Debug, WorthEntity)]
#[worth(name = "acme.invite")]
pub struct Invite {
    #[worth(weak_ref = "imported calendar references have no live targets")]
    pub ics: RawIcs,
    #[worth(weak_ref = "imported calendar references have no live targets")]
    pub note: Option<WideIcs>,
    pub sequence: u32,
}

/// The largest payload a column holds: its bound less a wire tag and a
/// length.
#[derive(Clone, Debug, PartialEq, WorthBinaryValue)]
#[worth(name = "acme.archive", opaque(layout = 1, max_bytes = 4294967278))]
pub struct Archive(pub Vec<u8>);

#[derive(Clone, Debug, PartialEq, WorthBinaryValue)]
#[worth(name = "acme.bundle")]
pub struct Bundle {
    pub invite: RawIcs,
    pub archive: Archive,
}

const STORED: DecodeBudget = DecodeBudget::STORED;

#[test]
fn an_opaque_payload_round_trips_from_empty_to_its_bound() {
    for length in [0, 1, 16] {
        let payload = RawIcs(vec![0x5A; length]);
        let bytes = encode_column(&payload).unwrap().into_vec();
        assert_eq!(bytes.len(), 8 + 4 + length);
        assert_eq!(decode_admitted::<RawIcs>(&bytes, STORED).unwrap(), payload);
        let field = encode_atomic(&payload).unwrap();
        assert_eq!(decode_atomic::<RawIcs>(&field).unwrap(), payload);
    }
    let nested = Attachment {
        payload: RawIcs(b"BEGIN:VCALENDAR".to_vec()),
        sequence: 3,
    };
    let bytes = encode_column(&nested).unwrap().into_vec();
    assert_eq!(
        decode_admitted::<Attachment>(&bytes, STORED).unwrap(),
        nested
    );
}

#[test]
fn a_payload_past_its_bound_is_refused_on_encode_and_on_decode() {
    let oversized = RawIcs(vec![1; 17]);
    let refusal = ValueError::TooLarge {
        length: 17,
        maximum: 16,
    };
    assert_eq!(encode_column(&oversized).map(drop), Err(refusal.clone()));
    assert!(matches!(
        encode_atomic(&oversized),
        Err(Error::Value(ValueError::TooLarge { .. }))
    ));
    // The same 17 bytes as a wider payload's column, re-tagged: the
    // length is refused against the bound before anything is reserved.
    let mut forged = encode_column(&WideIcs(vec![1; 17])).unwrap().into_vec();
    forged[..8].copy_from_slice(&RawIcs::FINGERPRINT.wire_tag().to_le_bytes());
    assert_eq!(decode_admitted::<RawIcs>(&forged, STORED), Err(refusal));
    // A length past the input is refused before the bound is consulted.
    forged[8..12].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(matches!(
        decode_admitted::<RawIcs>(&forged, STORED),
        Err(ValueError::CountExceedsInput { .. })
    ));
}

#[test]
fn the_declared_layout_is_carried_by_fingerprints_and_schema_descriptors() {
    let fingerprint = RawIcs::FINGERPRINT;
    assert_eq!(
        (fingerprint.namespace(), fingerprint.version()),
        ("acme.ics", 1)
    );
    assert_eq!(fingerprint.opaque_max_bytes(), Some(16));
    assert_eq!(Attachment::FINGERPRINT.opaque_max_bytes(), None);
    for other in [WideIcs::FINGERPRINT, RawIcsV2::FINGERPRINT] {
        assert_ne!(other.wire_tag(), fingerprint.wire_tag());
    }
    let bytes = encode_column(&RawIcs(vec![2; 4])).unwrap().into_vec();
    assert!(matches!(
        decode_admitted::<RawIcsV2>(&bytes, STORED),
        Err(ValueError::FingerprintMismatch { .. })
    ));
    let schema = Invite::ENTITY.schema().unwrap();
    let layout = |name| schema.field(name).unwrap().1.opaque.clone();
    assert_eq!(
        layout("ics"),
        Some(OpaqueLayout {
            namespace: "acme.ics".to_owned(),
            layout: 1,
            max_bytes: 16
        })
    );
    assert_eq!(layout("note").map(|layout| layout.max_bytes), Some(32));
    assert_eq!(layout("sequence"), None);
}

#[test]
fn opaque_payloads_together_never_take_a_column_past_its_bound() {
    let largest = ColumnWriter::MAX_OPAQUE_BYTES;
    assert_eq!(Archive::FINGERPRINT.opaque_max_bytes(), Some(largest));
    // Zeroed and never touched: refused before it is copied.
    let bundle = Bundle {
        invite: RawIcs(vec![1; 16]),
        archive: Archive(vec![0; largest]),
    };
    assert_eq!(
        encode_column(&bundle).map(|_| ()),
        Err(ValueError::TooLarge {
            length: 8 + (4 + 16) + (4 + largest),
            maximum: MAX_COLUMN_BYTES,
        })
    );
}
