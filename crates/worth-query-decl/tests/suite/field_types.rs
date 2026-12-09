//! Field types admit only values they hold exactly, and row decoding names
//! the field that refused.

use std::mem::size_of;

use worth_query_decl::{
    BoundedString, CanonicalF32, CanonicalF64, EntityId, EntityRef, Error, FieldPolicy, FieldType,
    IndexRef, InlineBytes, SecretEnvelope, SecretField, SpatialBox, Value, ValueError, ValueKind,
    WorthEntity, WorthManagedIndex, WorthRow, WorthSchema,
};

#[derive(Debug, WorthSchema)]
#[worth(entity = "acme.depot")]
pub struct Depot {
    pub code: BoundedString<8>,
}

#[derive(Debug, WorthSchema)]
#[worth(entity = "acme.crate")]
pub struct Crate {
    pub depot: EntityRef<Depot>,
    pub weight: u16,
    pub note: Option<BoundedString<16>>,
}

#[derive(WorthManagedIndex)]
#[worth(index = "acme.crates_by_weight", on = Crate, ordered(weight))]
pub struct CratesByWeight;

#[test]
fn field_type_entity_refs_refuse_ids_from_another_table() {
    let depot = EntityId::new(Depot::TABLE, 3, 1);
    assert_eq!(
        EntityRef::<Depot>::new(depot).expect("a depot id").id(),
        depot
    );
    let stray = EntityId::new(Crate::TABLE, 3, 1);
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
    let half = Value::Float(CanonicalF64::from_f64(0.5));
    assert_eq!(
        CanonicalF32::from_value(&half)
            .expect("exact in binary32")
            .to_f32(),
        0.5
    );
    let tenth = Value::Float(CanonicalF64::from_f64(0.1));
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
    let depot = EntityRef::<Depot>::new(EntityId::new(Depot::TABLE, 1, 0)).expect("a depot id");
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
fn field_type_secret_projection_and_envelope_share_one_stored_shape() {
    let read = <SecretField<BoundedString<8>> as FieldType>::SHAPE;
    let write = <SecretEnvelope as FieldType>::SHAPE;
    assert_eq!(read, write);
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
