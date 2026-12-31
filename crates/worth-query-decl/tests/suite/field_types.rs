//! Field types admit only values they hold exactly, and row decoding names
//! the field that refused.

use std::collections::{BTreeMap, BTreeSet};
use std::mem::size_of;

use worth_query_decl::{
    decode_admitted, encode_column, lowering::SecretEnvelope, lowering::TypeFingerprint,
    lowering::Value, lowering::ValueKind, BlobField, BoundedString, CanonicalF32, CanonicalF64,
    DecodeBudget, EntityId, EntityRef, Error, FieldPolicy, FieldType, IndexRef, InlineBytes,
    SecretField, SpatialBox, ValueError, WorthBinaryValue, WorthEntity, WorthManagedIndex,
    WorthRow,
};

#[derive(Debug, WorthEntity)]
#[worth(name = "acme.depot")]
pub struct Depot {
    pub code: BoundedString<8>,
}

#[derive(Debug, WorthEntity)]
#[worth(name = "acme.crate")]
pub struct Crate {
    #[worth(weak_ref = "depot of origin")]
    pub depot: EntityRef<Depot>,
    pub weight: u16,
    pub note: Option<BoundedString<16>>,
}

#[derive(Debug, WorthEntity)]
#[worth(name = "acme.label", unique(r#type))]
pub struct Label {
    pub r#type: BoundedString<8>,
}

#[derive(WorthManagedIndex)]
#[worth(name = "acme.crates_by_weight", on = Crate, ordered(weight))]
pub struct CratesByWeight;

#[test]
fn field_type_entity_refs_refuse_ids_from_another_table() {
    let depot = EntityId::new(Depot::ENTITY.table(), 3, 1);
    assert_eq!(
        EntityRef::<Depot>::new(depot).expect("a depot id").id(),
        depot
    );
    let stray = EntityId::new(Crate::ENTITY.table(), 3, 1);
    assert!(matches!(
        EntityRef::<Depot>::new(stray),
        Err(Error::WrongTable {
            entity: "acme.depot",
            ..
        })
    ));
    assert_eq!(size_of::<EntityRef<Depot>>(), size_of::<EntityId>());
    assert_eq!(size_of::<IndexRef<CratesByWeight>>(), 0);
    assert_eq!(
        <EntityRef<Depot> as FieldType>::SHAPE.target(),
        Some("acme.depot")
    );
}

#[test]
fn field_type_narrow_numbers_refuse_values_they_cannot_hold_exactly() {
    assert!(matches!(
        u16::from_value(&Value::UInt(70_000)),
        Err(Error::Value(ValueError::OutOfRange { what: "u16" }))
    ));
    assert!(matches!(
        i8::from_value(&Value::Int(-129)),
        Err(Error::Value(ValueError::OutOfRange { .. }))
    ));
    assert_eq!(i8::from_value(&Value::Int(-128)).expect("fits"), -128);
    let half = Value::Float(CanonicalF64::from_f64(0.5).expect("finite fixture"));
    assert_eq!(
        CanonicalF32::from_value(&half)
            .expect("exact in binary32")
            .to_f32(),
        0.5
    );
    let tenth = Value::Float(CanonicalF64::from_f64(0.1).expect("finite fixture"));
    assert!(matches!(
        CanonicalF32::from_value(&tenth),
        Err(Error::Value(ValueError::OutOfRange {
            what: "CanonicalF32"
        }))
    ));
    assert!(matches!(
        u16::from_value(&Value::Int(1)),
        Err(Error::FieldKind {
            expected: ValueKind::UInt,
            ..
        })
    ));
}

#[test]
fn field_type_bounded_shapes_refuse_invalid_construction() {
    assert!(SpatialBox::<2>::new([0.0, 1.0], [1.0, 0.0]).is_err());
    assert!(SpatialBox::<2>::new([f64::NAN, 0.0], [1.0, 1.0]).is_err());
    let unit = SpatialBox::<2>::new([0.0, 0.0], [1.0, 1.0]).expect("unit box");
    let corner = SpatialBox::<2>::new([1.0, 1.0], [2.0, 2.0]).expect("touching box");
    let apart = SpatialBox::<2>::new([1.5, 1.5], [2.0, 2.0]).expect("distant box");
    assert!(unit.intersects(&corner) && !unit.intersects(&apart));
    assert!(InlineBytes::<4>::new(vec![0; 5]).is_err());
    assert_eq!(
        InlineBytes::<4>::new(vec![1, 2])
            .expect("short bytes")
            .as_bytes(),
        &[1, 2]
    );
    assert!(BoundedString::<2>::new("abc").is_err());
}

#[test]
fn field_type_row_decoding_names_the_refusing_field() {
    let depot =
        EntityRef::<Depot>::new(EntityId::new(Depot::ENTITY.table(), 1, 0)).expect("a depot id");
    let slots = Crate {
        depot,
        weight: 12,
        note: None,
    }
    .into_slots()
    .expect("a crate writes");
    let mut wrong = slots.clone();
    wrong[1] = Some(Value::Bool(true));
    match Crate::from_slots(&wrong) {
        Err(Error::FieldKind {
            field,
            expected: ValueKind::UInt,
            found: ValueKind::Bool,
        }) => assert_eq!(field, "weight"),
        other => panic!("expected a kind refusal naming `weight`, got {other:?}"),
    }
    let mut missing = slots;
    missing[0] = None;
    assert!(
        matches!(Crate::from_slots(&missing), Err(Error::MissingField { field }) if field == "depot")
    );
    assert!(Crate::FIELDS[2].shape().is_optional());
}

#[test]
fn field_type_secret_projection_and_envelope_share_a_stored_shape_not_an_identity() {
    let read = <SecretField<BoundedString<8>> as FieldType>::SHAPE;
    let write = <SecretEnvelope as FieldType>::SHAPE;
    assert_eq!(read, write);
    let projection = <SecretField<BoundedString<8>>>::IDENTITY;
    assert_ne!(projection, SecretEnvelope::IDENTITY);
    assert_eq!(
        (read.kind(), read.policy()),
        (ValueKind::Secret, FieldPolicy::Secret)
    );
    assert!(matches!(
        SecretEnvelope::from_value(&Value::Bool(false)),
        Err(Error::FieldKind {
            expected: ValueKind::Secret,
            ..
        })
    ));
}

/// Field handles are checked against this identity, so each pair here is a
/// forgery `FieldRef::new` refuses (see `ui/forged_field_ref.rs`).
/// A generic value whose identity must carry its parameter's bound.
#[derive(WorthBinaryValue)]
#[worth(name = "acme.tag")]
pub struct Tag<T> {
    pub text: T,
}

#[test]
fn field_type_identities_tell_apart_types_of_one_stored_shape() {
    fn id<T: FieldType>() -> TypeFingerprint {
        T::IDENTITY
    }
    let pairs = [
        (id::<BoundedString<16>>(), id::<BoundedString<64>>()),
        (id::<InlineBytes<16>>(), id::<InlineBytes<64>>()),
        (id::<BlobField<u32>>(), id::<BlobField<u64>>()),
        (id::<EntityRef<Depot>>(), id::<EntityRef<Crate>>()),
        (id::<u16>(), id::<u64>()),
        (id::<CanonicalF32>(), id::<CanonicalF64>()),
        (id::<SpatialBox<2>>(), id::<SpatialBox<3>>()),
        (id::<Option<u16>>(), id::<u16>()),
        (
            id::<BTreeSet<BoundedString<16>>>(),
            id::<BTreeSet<BoundedString<64>>>(),
        ),
        (
            id::<BTreeMap<u16, InlineBytes<16>>>(),
            id::<BTreeMap<u16, InlineBytes<64>>>(),
        ),
        (
            id::<SecretField<BoundedString<16>>>(),
            id::<SecretField<BoundedString<64>>>(),
        ),
        (
            id::<BlobField<BoundedString<16>>>(),
            id::<BlobField<BoundedString<64>>>(),
        ),
        (
            id::<Tag<BoundedString<16>>>(),
            id::<Tag<BoundedString<64>>>(),
        ),
    ];
    for (left, right) in pairs {
        assert_ne!(
            left.wire_tag(),
            right.wire_tag(),
            "{left:?} and {right:?} collide"
        );
    }
    assert_eq!(Crate::FIELDS[1].identity(), id::<u16>());
    assert_eq!(Crate::FIELDS[1].sensitive().identity(), id::<u16>());
}

#[test]
fn field_type_spatial_boxes_have_one_zero_and_refuse_negative_zero_bytes() {
    let signed = SpatialBox::<1>::new([0.0], [-0.0]).expect("a degenerate box at zero");
    let unsigned = SpatialBox::<1>::new([0.0], [0.0]).expect("a degenerate box at zero");
    assert_eq!(signed, unsigned);
    assert_eq!(signed.max()[0].to_bits(), 0.0f64.to_bits());
    let mut bytes = encode_column(&unsigned).expect("a box encodes").into_vec();
    let last = bytes.len() - 1;
    bytes[last] = 0x80;
    assert!(matches!(
        decode_admitted::<SpatialBox<1>>(&bytes, DecodeBudget::STORED),
        Err(ValueError::NonCanonical { .. })
    ));
}

#[test]
fn field_type_raw_identifiers_persist_without_their_prefix() {
    assert_eq!(Label::FIELDS[0].name(), "type");
    assert_eq!(Label::TYPE.name(), "type");
    assert_eq!(
        Label::ENTITY.unique_decls()[0].fields().collect::<Vec<_>>(),
        [0]
    );
}
