//! A field's identity is its complete type. A framed type folds into an
//! enclosing wire tag by its lineage alone, so `Holder<Gauge<u16>>` and
//! `Holder<Gauge<u32>>` share a wire tag; their identities, and the field
//! references, memo keys and naming labels built on them, stay distinct.
//! So does an evolving type's from an unframed twin writing the same bytes.

use std::panic::{catch_unwind, UnwindSafe};

use worth_query_decl::lowering::{FieldRef, FieldType};
use worth_query_decl::{lowering::TypeFingerprint, WorthBinaryValue, WorthEntity};

#[derive(Clone, Debug, PartialEq, WorthBinaryValue)]
#[worth(name = "acme.gauge", version = 2)]
pub struct Gauge<T> {
    pub reading: T,
    #[worth(since = 2)]
    pub serial: u8,
}

/// `Gauge`'s namespace, version and fields, without its evolution.
#[derive(Clone, Debug, PartialEq, WorthBinaryValue)]
#[worth(name = "acme.gauge", version = 2)]
pub struct Twin<T> {
    pub reading: T,
    pub serial: u8,
}

#[derive(Clone, Debug, PartialEq, WorthBinaryValue)]
#[worth(name = "acme.holder")]
pub struct Holder<T> {
    pub gauge: Gauge<T>,
}

#[derive(WorthEntity)]
#[worth(name = "acme.panel")]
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
    // The framed type itself names its fields' types in its own wire tag,
    // and its identity names its evolution too: an unframed twin writes
    // the same bytes under the same tag, and is another type.
    let gauge = <Gauge<u16> as FieldType>::IDENTITY;
    same_lineage_other_type(gauge, <Twin<u16> as FieldType>::IDENTITY);
    assert!(gauge.evolves() && !<Twin<u16> as FieldType>::IDENTITY.evolves());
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
fn a_field_reference_refuses_another_instantiation_or_an_unframed_twin_of_a_framed_type() {
    assert_eq!(FieldRef::<Panel, Option<Gauge<u16>>>::new(0).position(), 0);
    assert_eq!(FieldRef::<Panel, Holder<u16>>::new(1).position(), 1);
    for message in [
        refusal(|| FieldRef::<Panel, Option<Gauge<u32>>>::new(0)),
        refusal(|| FieldRef::<Panel, Holder<u32>>::new(1)),
        refusal(|| FieldRef::<Panel, Option<Twin<u16>>>::new(0)),
    ] {
        assert!(
            message.contains("FieldRef value type differs from the declared field type"),
            "{message}"
        );
    }
}
