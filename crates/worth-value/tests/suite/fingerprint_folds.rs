//! Known-answer vectors for the fingerprint fold, computed outside Rust
//! from its definition (FNV-1a 64 over each name's length and bytes and
//! each tag's eight little-endian bytes). A change to the fold moves every
//! stored wire tag; these vectors catch it before any reader does.

use worth_value::{TypeFingerprint, WorthBinaryValue};

#[test]
fn struct_and_enum_folds_match_their_known_answers() {
    let point = TypeFingerprint::__derived_new("acme.point", 1)
        .__derived_field("x", i64::FINGERPRINT)
        .__derived_field("y", i64::FINGERPRINT);
    assert_eq!(point.wire_tag(), 0x5604_82f7_674d_39f9);
    let shape = TypeFingerprint::__derived_new("acme.shape", 1)
        .__derived_variant(1, "dot")
        .__derived_variant(4, "segment")
        .__derived_field("length", u32::FINGERPRINT);
    assert_eq!(shape.wire_tag(), 0x822d_c883_5352_5cea);
}

#[test]
fn a_framed_field_folds_its_lineage_and_keeps_its_own_wire_tag() {
    let fields = TypeFingerprint::__derived_new("acme.reading", 2)
        .__derived_field("celsius", i32::FINGERPRINT)
        .__derived_field("humidity", u8::FINGERPRINT);
    let framed = fields.__derived_framed(&[1, 2]);
    assert!(framed.is_framed() && !fields.is_framed());
    assert_eq!(framed.wire_tag(), fields.wire_tag());
    assert_eq!(framed.wire_tag(), 0x9974_9862_ef08_8a0e);
    let holder = |reading| {
        TypeFingerprint::__derived_new("acme.station", 1).__derived_field("reading", reading)
    };
    assert_eq!(holder(framed).wire_tag(), 0x7ff8_6585_5521_b5e3);
    // Any layout of the same lineage folds identically into the wire tag;
    // an unframed one folds its full tag.
    let later = framed.__derived_field("sensor", u16::FINGERPRINT);
    assert_eq!(holder(later).wire_tag(), holder(framed).wire_tag());
    assert_ne!(holder(fields).wire_tag(), holder(framed).wire_tag());
    // Identity folds every field's complete type and the framing with its
    // schedule: an evolving type is neither its unframed twin nor one
    // evolving on another schedule, alone or held, and a later layout is
    // another type. A type that does not evolve keeps one tag.
    let rescheduled = fields.__derived_framed(&[2, 2]);
    assert_eq!(rescheduled.wire_tag(), framed.wire_tag());
    assert_eq!(fields.identity_tag(), fields.wire_tag());
    assert_ne!(framed.identity_tag(), fields.identity_tag());
    assert_ne!(rescheduled.identity_tag(), framed.identity_tag());
    assert_ne!(holder(framed).identity_tag(), holder(fields).identity_tag());
    assert_ne!(
        holder(framed).identity_tag(),
        holder(rescheduled).identity_tag()
    );
    assert_ne!(holder(later).identity_tag(), holder(framed).identity_tag());
    assert_ne!(holder(later), holder(framed));
}

#[test]
fn evolution_propagates_to_every_type_holding_an_evolving_one() {
    let reading = TypeFingerprint::__derived_new("acme.reading", 2)
        .__derived_field("celsius", i32::FINGERPRINT)
        .__derived_framed(&[2]);
    let station =
        TypeFingerprint::__derived_new("acme.station", 1).__derived_field("reading", reading);
    let list = Vec::<u8>::FINGERPRINT;
    assert!(reading.evolves() && station.evolves());
    assert!(!station.is_framed() && !list.evolves() && !i64::FINGERPRINT.evolves());
    let outer = TypeFingerprint::__derived_new("acme.site", 1)
        .__derived_field("list", list)
        .__derived_field("station", station);
    assert!(outer.evolves());
}

#[test]
fn an_opaque_fold_binds_its_byte_bound() {
    let payload = TypeFingerprint::__derived_new("acme.ics", 1).__derived_opaque(16);
    assert_eq!(payload.wire_tag(), 0xfa45_d981_a6d0_a3ba);
    assert_eq!(payload.opaque_max_bytes(), Some(16));
    let wider = TypeFingerprint::__derived_new("acme.ics", 1).__derived_opaque(17);
    assert_ne!(wider.wire_tag(), payload.wire_tag());
}
