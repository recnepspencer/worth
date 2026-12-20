//! A field's identity is its complete type. A framed type folds into an
//! enclosing wire tag by its lineage alone, so `Holder<Gauge<u16>>` and
//! `Holder<Gauge<u32>>` share a wire tag; their identities, and the field
//! references, memo keys and naming labels built on them, stay distinct.

use std::panic::{catch_unwind, UnwindSafe};

use worth_query_decl::{FieldRef, FieldType, TypeFingerprint, WorthBinaryValue, WorthSchema};

#[derive(Clone, Debug, PartialEq, WorthBinaryValue)]
#[worth(namespace = "acme.gauge", version = 2)]
pub struct Gauge<T> {
    pub reading: T,
    #[worth(since = 2)]
    pub serial: u8,
}

#[derive(Clone, Debug, PartialEq, WorthBinaryValue)]
#[worth(namespace = "acme.holder")]
pub struct Holder<T> {
    pub gauge: Gauge<T>,
}

#[derive(WorthSchema)]
#[worth(entity = "acme.panel")]
pub struct Panel {
    pub reading: Option<Gauge<u16>>,
    pub holder: Holder<u16>,
}

/// Two instantiations that share a wire tag and nothing else.
fn same_lineage_other_type(narrow: TypeFingerprint, wide: TypeFingerprint) {
    assert_eq!(narrow.wire_tag(), wide.wire_tag());
    assert_ne!(narrow.identity_tag(), wide.identity_tag());
    assert_ne!(narrow.schema_digest(), wide.schema_digest());
    assert_ne!(narrow, wide);
}

#[test]
fn enclosing_and_optional_types_over_a_framed_type_keep_distinct_identities() {
    same_lineage_other_type(
        <Holder<u16> as FieldType>::IDENTITY,
        <Holder<u32> as FieldType>::IDENTITY,
    );
    same_lineage_other_type(
        <Option<Gauge<u16>> as FieldType>::IDENTITY,
        <Option<Gauge<u32>> as FieldType>::IDENTITY,
    );
    // The framed type itself names its fields' types in its own wire tag.
    let gauge = <Gauge<u16> as FieldType>::IDENTITY;
    assert_eq!(gauge.identity_tag(), gauge.wire_tag());
    assert_ne!(
        gauge.wire_tag(),
        <Gauge<u32> as FieldType>::IDENTITY.wire_tag()
    );
    // With no framed type inside, identity and wire tag are one.
    let plain = <Option<u16> as FieldType>::IDENTITY;
    assert_eq!(plain.identity_tag(), plain.wire_tag());
}

/// The panic message of `build`, which must panic.
fn refusal<R>(build: impl FnOnce() -> R + UnwindSafe) -> String {
    match catch_unwind(build) {
        Ok(_) => panic!("the field reference should be refused"),
        Err(payload) => match payload.downcast_ref::<&str>() {
            Some(message) => (*message).to_owned(),
            None => payload
                .downcast_ref::<String>()
                .cloned()
                .unwrap_or_default(),
        },
    }
}

#[test]
fn a_field_reference_refuses_another_instantiation_of_a_framed_type() {
    assert_eq!(FieldRef::<Panel, Option<Gauge<u16>>>::new(0).position(), 0);
    assert_eq!(FieldRef::<Panel, Holder<u16>>::new(1).position(), 1);
    for message in [
        refusal(|| FieldRef::<Panel, Option<Gauge<u32>>>::new(0)),
        refusal(|| FieldRef::<Panel, Holder<u32>>::new(1)),
    ] {
        assert!(
            message.contains("FieldRef value type differs from the declared field type"),
            "{message}"
        );
    }
}
