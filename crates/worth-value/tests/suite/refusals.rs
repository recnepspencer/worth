//! Hostile bytes are refused before they cost more than their own length.
use std::collections::{BTreeMap, BTreeSet};

use worth_value::{
    decode_admitted, encode_column, DecodeBudget, Error, TypeFingerprint, WorthBinaryValue,
};

/// `T`'s wire tag followed by `payload`.
fn column<T: WorthBinaryValue>(payload: &[u8]) -> Vec<u8> {
    let mut bytes = T::FINGERPRINT.wire_tag().to_le_bytes().to_vec();
    bytes.extend_from_slice(payload);
    bytes
}

#[test]
fn a_foreign_fingerprint_is_refused() {
    let bytes = encode_column(&7u32).unwrap();
    let refused = decode_admitted::<i32>(bytes.as_bytes(), DecodeBudget::STORED);
    assert!(
        matches!(refused, Err(Error::FingerprintMismatch { .. })),
        "{refused:?}"
    );
    let renamed =
        TypeFingerprint::__derived_new("acme.point", 1).__derived_field("x", i64::FINGERPRINT);
    let retyped =
        TypeFingerprint::__derived_new("acme.point", 1).__derived_field("x", u64::FINGERPRINT);
    let bumped =
        TypeFingerprint::__derived_new("acme.point", 2).__derived_field("x", i64::FINGERPRINT);
    let other =
        TypeFingerprint::__derived_new("acme.point", 1).__derived_field("y", i64::FINGERPRINT);
    let tags = [renamed, retyped, bumped, other].map(TypeFingerprint::wire_tag);
    let distinct: BTreeSet<u64> = tags.into_iter().collect();
    assert_eq!(
        distinct.len(),
        4,
        "field name, field type and version all matter"
    );
}

#[test]
fn a_count_of_u32_max_is_refused_before_allocating() {
    let hostile = column::<Vec<u64>>(&u32::MAX.to_le_bytes());
    assert_eq!(
        decode_admitted::<Vec<u64>>(&hostile, DecodeBudget::STORED),
        Err(Error::CountExceedsInput {
            count: u64::from(u32::MAX),
            remaining: 0
        })
    );
    let mut claims_more = column::<Vec<bool>>(&1_000u32.to_le_bytes());
    claims_more.extend([1; 999]);
    assert!(matches!(
        decode_admitted::<Vec<bool>>(&claims_more, DecodeBudget::STORED),
        Err(Error::CountExceedsInput {
            count: 1_000,
            remaining: 999
        })
    ));
}

#[test]
fn a_trailing_byte_is_refused() {
    let mut bytes = encode_column(&5u64).unwrap().into_vec();
    bytes.push(0);
    assert_eq!(
        decode_admitted::<u64>(&bytes, DecodeBudget::STORED),
        Err(Error::TrailingBytes { extra: 1 })
    );
}

#[test]
fn a_boolean_byte_other_than_zero_or_one_is_refused() {
    assert_eq!(
        decode_admitted::<bool>(&column::<bool>(&[2]), DecodeBudget::STORED),
        Err(Error::InvalidBool { byte: 2 })
    );
    assert_eq!(
        decode_admitted::<bool>(&column::<bool>(&[1]), DecodeBudget::STORED),
        Ok(true)
    );
}

#[test]
fn map_and_set_keys_must_strictly_ascend() {
    let mut descending = 2u32.to_le_bytes().to_vec();
    descending.extend([9, 0, 0, 0, 1, 3, 0, 0, 0, 0]);
    let refused = decode_admitted::<BTreeMap<u32, bool>>(
        &column::<BTreeMap<u32, bool>>(&descending),
        DecodeBudget::STORED,
    );
    assert!(
        matches!(refused, Err(Error::NonCanonical { .. })),
        "{refused:?}"
    );
    let mut repeated = 2u32.to_le_bytes().to_vec();
    repeated.extend([4, 0, 0, 0, 4, 0, 0, 0]);
    let refused =
        decode_admitted::<BTreeSet<u32>>(&column::<BTreeSet<u32>>(&repeated), DecodeBudget::STORED);
    assert!(
        matches!(refused, Err(Error::NonCanonical { .. })),
        "{refused:?}"
    );
}

#[test]
fn truncated_input_reports_what_was_missing() {
    let bytes = encode_column(&5u64).unwrap();
    let cut = &bytes.as_bytes()[..bytes.as_bytes().len() - 3];
    assert_eq!(
        decode_admitted::<u64>(cut, DecodeBudget::STORED),
        Err(Error::Truncated {
            needed: 8,
            available: 5
        })
    );
}

#[test]
fn a_non_canonical_nan_is_refused() {
    let quiet_payload = f64::NAN.to_bits() | 1;
    let bytes = column::<worth_value::CanonicalF64>(&quiet_payload.to_le_bytes());
    let refused = decode_admitted::<worth_value::CanonicalF64>(&bytes, DecodeBudget::STORED);
    assert!(
        matches!(refused, Err(Error::NonCanonical { .. })),
        "{refused:?}"
    );
}
