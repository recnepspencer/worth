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
