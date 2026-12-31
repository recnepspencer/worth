//! `#[derive(WorthScalar)]`: validated newtypes over `BoundedString<N>` and
//! `InlineBytes<N>` enforce their check on both construction and wire/slot
//! decoding, carry distinct type fingerprints, and satisfy `KeyDomain`.

use worth_query_decl::lowering::{decode_admitted, encode_column, DecodeBudget, FieldType, Value};
use worth_query_decl::{
    worth_program, BoundedString, BranchAuthorization, InlineBytes, ProgramDecl, RebacPolicy,
    WorthBinaryValue, WorthEntity, WorthIndex, WorthScalar,
};

fn sku_rule(value: &str) -> bool {
    !value.is_empty()
        && value
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'-')
}

fn email_rule(value: &str) -> Result<(), &'static str> {
    if value.contains('@') && !value.contains(' ') {
        Ok(())
    } else {
        Err("email must contain '@' without spaces")
    }
}

fn digest_rule(bytes: &[u8]) -> Result<(), &'static str> {
    if bytes.len() == 32 && bytes.iter().any(|&b| b != 0) {
        Ok(())
    } else {
        Err("digest must be 32 non-zero bytes")
    }
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, WorthScalar)]
#[worth(name = "workshop.sku", max = 32, check = sku_rule)]
pub struct Sku(BoundedString<32>);

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, WorthScalar)]
#[worth(name = "workshop.email", max = 32, check = email_rule)]
pub struct Email(BoundedString<32>);

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, WorthScalar)]
#[worth(name = "sso.digest", max = 32, check = digest_rule)]
pub struct DigestKey(InlineBytes<32>);

#[derive(WorthEntity)]
#[worth(name = "workshop.part", structural)]
pub struct Part {
    #[worth(index(ordered, unique))]
    pub sku: Sku,
    pub contact: Email,
    #[worth(index(ordered))]
    pub digest: DigestKey,
}

#[derive(WorthIndex)]
#[worth(name = "workshop.part_by_sku_digest", on = Part, ordered(sku, digest))]
pub struct PartBySkuDigest;

worth_program! {
    pub struct ScalarApp;
    name: "workshop.scalars",
    declare: [Part, PartBySkuDigest],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn worth_scalar_validates_construction_and_exposes_readonly_accessors() {
    let sku = Sku::new("BOLT-M8").expect("valid sku");
    assert_eq!(sku.as_str(), "BOLT-M8");
    assert!(Sku::new("").is_err());
    assert!(Sku::new("bad sku").is_err());
    assert!(Sku::new("A".repeat(33)).is_err());

    let email = Email::new("ops@worth.dev").expect("valid email");
    assert_eq!(email.as_str(), "ops@worth.dev");
    assert!(Email::new("missing-at").is_err());

    let mut raw = [0u8; 32];
    raw[0] = 7;
    let digest = DigestKey::new(raw).expect("valid digest");
    assert_eq!(digest.as_bytes(), &raw);
    assert!(DigestKey::new([0u8; 32]).is_err());
    assert!(DigestKey::new([1u8; 16]).is_err());
}

#[test]
fn worth_scalar_runs_check_on_wire_and_slot_decode() {
    // Wire decode: craft a valid Sku column payload, then splice an invalid
    // BoundedString<32> body under Sku's wire tag.
    let valid_sku = Sku::new("NUT-10").expect("valid");
    let encoded_valid = encode_column(&valid_sku).expect("encode");
    let decoded: Sku =
        decode_admitted(encoded_valid.as_bytes(), DecodeBudget::STORED).expect("decode valid");
    assert_eq!(decoded, valid_sku);

    let invalid_text = BoundedString::<32>::new("invalid lowercase").expect("bounded");
    let raw_bytes = encode_column(&invalid_text).expect("encode raw");
    let mut forged = Sku::FINGERPRINT.wire_tag().to_le_bytes().to_vec();
    forged.extend_from_slice(&raw_bytes.as_bytes()[8..]);
    assert!(decode_admitted::<Sku>(&forged, DecodeBudget::STORED).is_err());

    // Slot decode refuses invalid values as well.
    assert!(Sku::from_value(&Value::text("invalid lowercase")).is_err());
    assert!(Email::from_value(&Value::text("no-at-sign")).is_err());

    // InlineBytes wire + slot decode refuses all-zero digest.
    let invalid_digest = InlineBytes::<32>::new([0u8; 32]).expect("bounded");
    let raw_digest = encode_column(&invalid_digest).expect("encode raw");
    let mut forged_digest = DigestKey::FINGERPRINT.wire_tag().to_le_bytes().to_vec();
    forged_digest.extend_from_slice(&raw_digest.as_bytes()[8..]);
    assert!(decode_admitted::<DigestKey>(&forged_digest, DecodeBudget::STORED).is_err());
    assert!(DigestKey::from_value(&Value::Bytes(
        worth_query_decl::lowering::RawBytes::try_new(vec![0u8; 32]).expect("raw")
    ))
    .is_err());
}

#[test]
fn worth_scalar_types_carry_distinct_fingerprints_and_index_cleanly() {
    assert_ne!(Sku::FINGERPRINT, Email::FINGERPRINT);
    assert_ne!(Sku::IDENTITY, Email::IDENTITY);
    assert_ne!(Sku::FINGERPRINT, BoundedString::<32>::FINGERPRINT);
    assert_ne!(DigestKey::FINGERPRINT, InlineBytes::<32>::FINGERPRINT);

    let sku = Sku::new("BOLT-M8").expect("valid");
    let bytes = encode_column(&sku).expect("encode");
    assert!(decode_admitted::<Email>(bytes.as_bytes(), DecodeBudget::STORED).is_err());

    let program = ProgramDecl::of::<ScalarApp>().expect("scalar program assembles");
    assert!(program.entity("workshop.part").is_some());

    let mut raw = [0u8; 32];
    raw[31] = 1;
    let _probe = PartBySkuDigest::exact((sku, DigestKey::new(raw).expect("valid")));
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, WorthBinaryValue)]
#[worth(name = "workshop.tier")]
#[repr(u8)]
pub enum Tier {
    Low = 1,
    Mid = 2,
    High = 200,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, WorthBinaryValue)]
#[worth(name = "workshop.other_tier")]
#[repr(u8)]
pub enum OtherTier {
    First = 1,
    Second = 2,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthBinaryValue)]
#[worth(name = "workshop.wide_tier")]
#[repr(u16)]
pub enum WideTier {
    Small = 2,
    Large = 256,
}

#[derive(WorthEntity)]
#[worth(name = "workshop.ticket", structural)]
pub struct Ticket {
    pub tier: Tier,
}

#[derive(WorthIndex)]
#[worth(name = "workshop.ticket_by_tier", on = Ticket, ordered(tier))]
pub struct TicketByTier;

worth_program! {
    pub struct EnumKeyApp;
    name: "workshop.enum_keys",
    declare: [Ticket, TicketByTier],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn repr_u8_enum_is_key_domain_and_repr_u16_enum_is_not() {
    assert!(Tier::SHAPE.is_key_domain());
    assert!(!WideTier::SHAPE.is_key_domain());

    let program = ProgramDecl::of::<EnumKeyApp>().expect("u8 enum index assembles");
    assert!(program.entity("workshop.ticket").is_some());

    // Single-byte tags preserve numeric tag order under canonical Value::Bytes ordering.
    let bytes = |tier: Tier| match tier.to_value().expect("tier value") {
        Value::Bytes(raw) => raw.as_bytes().to_vec(),
        other => panic!("expected bytes value, got {other:?}"),
    };
    let (low, mid, high) = (bytes(Tier::Low), bytes(Tier::Mid), bytes(Tier::High));
    assert!(low < mid && mid < high);

    // Typed ordered probes compile cleanly for the #[repr(u8)] enum.
    let _exact = TicketByTier::exact(Tier::Mid);
    let _pred = TicketByTier::pred(Tier::High);
    let _succ = TicketByTier::succ(Tier::Low);
}

#[test]
fn interval_index_refuses_distinct_worth_scalar_or_enum_endpoint_types() {
    use worth_query_decl::lowering::{IndexDecl, IndexKind, ProgramParts, WorthEntity as _};

    // Distinct WorthScalar types share ValueKind::Text but carry distinct nominal key identities.
    assert!(!Sku::SHAPE.same_key_type(Email::SHAPE));
    assert!(Sku::SHAPE.same_key_type(Sku::SHAPE));
    assert!(Sku::SHAPE.same_key_type(Sku::SHAPE.optional()));

    // Distinct #[repr(u8)] enums share ValueKind::Bytes but carry distinct nominal key identities.
    assert!(!Tier::SHAPE.same_key_type(OtherTier::SHAPE));
    assert!(Tier::SHAPE.same_key_type(Tier::SHAPE));

    #[derive(WorthEntity)]
    #[worth(name = "workshop.mismatched_scalar_span", structural)]
    struct ScalarSpan {
        start: Sku,
        end: Email,
    }
    const SCALAR_PARTS: ProgramParts =
        ProgramParts::new()
            .entities(&[ScalarSpan::ENTITY])
            .indexes(&[IndexDecl::new(
                "workshop.bad_scalar_span",
                "workshop.mismatched_scalar_span",
                IndexKind::Interval { start: 0, end: 1 },
            )]);
    let err = ProgramDecl::assemble("workshop.bad_scalar_span_app", 1, &SCALAR_PARTS)
        .expect_err("distinct WorthScalar interval endpoints must be refused");
    assert!(
        err.to_string()
            .contains("interval start and end fields must have the same type"),
        "unexpected error: {err}"
    );

    #[derive(WorthEntity)]
    #[worth(name = "workshop.mismatched_enum_span", structural)]
    struct EnumSpan {
        start: Tier,
        end: OtherTier,
    }
    const ENUM_PARTS: ProgramParts =
        ProgramParts::new()
            .entities(&[EnumSpan::ENTITY])
            .indexes(&[IndexDecl::new(
                "workshop.bad_enum_span",
                "workshop.mismatched_enum_span",
                IndexKind::Interval { start: 0, end: 1 },
            )]);
    let err = ProgramDecl::assemble("workshop.bad_enum_span_app", 1, &ENUM_PARTS)
        .expect_err("distinct #[repr(u8)] enum interval endpoints must be refused");
    assert!(
        err.to_string()
            .contains("interval start and end fields must have the same type"),
        "unexpected error: {err}"
    );
}
