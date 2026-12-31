//! Derived binary values: fingerprinted little-endian columns, explicit enum
//! tags, map shapes, bounded decoding, and refusals of bytes another type
//! wrote even when the layouts are identical.

use std::collections::BTreeMap;

use worth_query_decl::lowering::{decode_admitted, encode_column, DecodeBudget, ValueError};
use worth_query_decl::{
    lowering::decode_atomic, lowering::encode_atomic, lowering::encode_key,
    lowering::TypeFingerprint, BoundedString, Error, WorthBinaryValue,
};

#[derive(Clone, Debug, PartialEq, WorthBinaryValue)]
#[worth(name = "acme.meters")]
pub struct Meters {
    pub value: u32,
}

#[derive(Clone, Debug, PartialEq, WorthBinaryValue)]
#[worth(name = "acme.feet")]
pub struct Feet {
    pub value: u32,
}

#[derive(Clone, Debug, PartialEq, WorthBinaryValue)]
#[worth(name = "acme.meters", version = 2)]
pub struct MetersV2 {
    pub value: u32,
}

#[derive(Clone, Debug, PartialEq, WorthBinaryValue)]
#[worth(name = "acme.meters")]
pub struct MetersRenamed {
    pub length: u32,
}

#[derive(Clone, Debug, PartialEq, WorthBinaryValue)]
#[worth(name = "acme.shape")]
#[repr(u8)]
pub enum Shape {
    Dot = 1,
    Segment { length: u32 } = 4,
    Labeled(BoundedString<8>) = 9,
}

#[derive(Clone, Debug, PartialEq, WorthBinaryValue)]
#[worth(name = "acme.wide")]
#[repr(u16)]
pub enum Wide {
    Low = 1,
    High = 700,
}

#[derive(Clone, Debug, PartialEq, WorthBinaryValue)]
#[worth(name = "acme.pair")]
pub struct Pair<T> {
    pub left: T,
    pub right: T,
}

#[derive(Clone, Debug, PartialEq, WorthBinaryValue)]
#[worth(name = "acme.inventory")]
pub struct Inventory {
    pub counts: BTreeMap<u32, BoundedString<8>>,
    pub shape: Shape,
}

#[derive(Clone, Debug, PartialEq, WorthBinaryValue)]
#[worth(name = "acme.tagged")]
pub struct Tagged {
    pub r#type: u32,
}

#[test]
fn binary_value_raw_identifiers_persist_without_their_prefix() {
    let expected =
        TypeFingerprint::__derived_new("acme.tagged", 1).__derived_field("type", u32::FINGERPRINT);
    assert_eq!(Tagged::FINGERPRINT, expected);
}

#[test]
fn binary_value_columns_are_little_endian_while_keys_are_big_endian() {
    let column = encode_column(&Meters { value: 1 }).expect("meters encode");
    assert_eq!(
        &column.as_bytes()[..8],
        &Meters::FINGERPRINT.wire_tag().to_le_bytes()
    );
    assert_eq!(&column.as_bytes()[8..], &[1, 0, 0, 0]);
    assert_eq!(encode_key(&1u32).as_bytes(), &[0, 0, 0, 1]);
    assert_eq!(column.decode().expect("meters decode"), Meters { value: 1 });
    assert_eq!(Meters::MIN_WIRE_BYTES, 4);
}

#[test]
fn binary_value_identical_layouts_with_different_fingerprints_refuse_cross_decoding() {
    let bytes = encode_column(&Meters { value: 7 })
        .expect("meters encode")
        .into_vec();
    for refusal in [
        decode_admitted::<Feet>(&bytes, DecodeBudget::STORED).map(drop),
        decode_admitted::<MetersV2>(&bytes, DecodeBudget::STORED).map(drop),
        decode_admitted::<MetersRenamed>(&bytes, DecodeBudget::STORED).map(drop),
    ] {
        assert!(
            matches!(refusal, Err(ValueError::FingerprintMismatch { .. })),
            "{refusal:?}"
        );
    }
    assert_eq!(
        &bytes[8..],
        &encode_column(&Feet { value: 7 })
            .expect("feet encode")
            .as_bytes()[8..]
    );
    let value = encode_atomic(&Meters { value: 7 }).expect("meters field value");
    assert!(matches!(
        decode_atomic::<Feet>(&value),
        Err(Error::Value(ValueError::FingerprintMismatch { .. }))
    ));
    assert_eq!(
        decode_atomic::<Meters>(&value).expect("meters field"),
        Meters { value: 7 }
    );
    assert_ne!(Pair::<u32>::FINGERPRINT, Pair::<i32>::FINGERPRINT);
}

#[test]
fn binary_value_enums_persist_their_explicit_tags() {
    let shapes = [
        Shape::Dot,
        Shape::Segment { length: 3 },
        Shape::Labeled(BoundedString::new("north").expect("short label")),
    ];
    for (shape, tag) in shapes.into_iter().zip([1u8, 4, 9]) {
        let bytes = encode_column(&shape).expect("shape encodes").into_vec();
        assert_eq!(bytes[8], tag);
        assert_eq!(
            decode_admitted::<Shape>(&bytes, DecodeBudget::STORED).expect("shape decodes"),
            shape
        );
    }
    let mut bytes = encode_column(&Shape::Dot).expect("dot encodes").into_vec();
    bytes[8] = 2;
    assert!(matches!(
        decode_admitted::<Shape>(&bytes, DecodeBudget::STORED),
        Err(ValueError::UnknownTag { tag: 2 })
    ));
    let wide = encode_column(&Wide::High).expect("wide encodes").into_vec();
    assert_eq!(&wide[8..], &700u16.to_le_bytes());
    assert_eq!((Shape::MIN_WIRE_BYTES, Wide::MIN_WIRE_BYTES), (1, 2));
}

#[test]
fn binary_value_maps_and_bounded_text_round_trip_and_refuse_overlong_input() {
    let inventory = Inventory {
        counts: BTreeMap::from([
            (2, BoundedString::new("bolts").expect("short")),
            (1, BoundedString::new("nuts").expect("short")),
        ]),
        shape: Shape::Segment { length: 12 },
    };
    let bytes = encode_column(&inventory)
        .expect("inventory encodes")
        .into_vec();
    assert_eq!(
        decode_admitted::<Inventory>(&bytes, DecodeBudget::STORED).expect("inventory decodes"),
        inventory
    );
    assert!(matches!(
        decode_admitted::<Inventory>(&bytes[..bytes.len() - 1], DecodeBudget::STORED),
        Err(ValueError::Truncated { .. })
    ));
    let mut trailing = bytes.clone();
    trailing.push(0);
    assert!(matches!(
        decode_admitted::<Inventory>(&trailing, DecodeBudget::STORED),
        Err(ValueError::TrailingBytes { extra: 1 })
    ));
    let mut long = encode_column(&String::from("far too long"))
        .expect("text encodes")
        .into_vec();
    long[..8].copy_from_slice(&BoundedString::<8>::FINGERPRINT.wire_tag().to_le_bytes());
    assert!(matches!(
        decode_admitted::<BoundedString<8>>(&long, DecodeBudget::STORED),
        Err(ValueError::TooLarge {
            length: 12,
            maximum: 8
        })
    ));
    assert!(BoundedString::<4>::new("north").is_err());
}
