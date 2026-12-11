//! Sealed fields: bound to one field, rotation-invariant commitments,
//! retirement, and redaction.
use worth_id::{EntityId, HomeId, TableId};
use worth_value::{
    decode_admitted, encode_column, reveal_secret, rotate_secret, seal_secret, CipherSuite,
    DecodeBudget, Error, KeyVersion, KmsScope, LocalKmsProvider, SecretBinding, SecretEnvelope,
    SecretField, SecretInput,
};

struct Fixture {
    provider: LocalKmsProvider,
    scope: KmsScope,
    other_scope: KmsScope,
}

impl Fixture {
    fn new() -> Self {
        Self {
            provider: LocalKmsProvider::from_master_key([7; 32]),
            scope: KmsScope::new("tenant-a").unwrap(),
            other_scope: KmsScope::new("tenant-b").unwrap(),
        }
    }

    fn binding(&self, slot: u64, field: &'static str) -> SecretBinding<'_> {
        SecretBinding {
            home: HomeId::from_bytes([3; 16]),
            entity: EntityId::new(TableId::new(6), slot, 1),
            aspect: "payments",
            field,
            scope: &self.scope,
        }
    }

    fn seal(&self, text: &str) -> SecretEnvelope {
        let input = SecretInput::new(&text.to_owned()).unwrap();
        seal_secret(&self.provider, self.binding(7, "card"), &input).unwrap()
    }

    fn reveal(
        &self,
        envelope: &SecretEnvelope,
        binding: SecretBinding<'_>,
    ) -> Result<String, Error> {
        reveal_secret::<String>(&self.provider, binding, envelope)
            .map(|secret| secret.expose().clone())
    }
}

#[test]
fn a_sealed_field_reveals_only_at_its_own_binding() {
    let fixture = Fixture::new();
    let envelope = fixture.seal("4111-1111");
    assert_eq!(
        fixture.reveal(&envelope, fixture.binding(7, "card")),
        Ok("4111-1111".to_owned())
    );
    assert_eq!(
        fixture.reveal(&envelope, fixture.binding(8, "card")),
        Err(Error::SecretTampered)
    );
    assert_eq!(
        fixture.reveal(&envelope, fixture.binding(7, "pin")),
        Err(Error::SecretTampered)
    );
    let foreign_scope = SecretBinding {
        scope: &fixture.other_scope,
        ..fixture.binding(7, "card")
    };
    assert_eq!(
        fixture.reveal(&envelope, foreign_scope),
        Err(Error::SecretTampered)
    );
    let as_number = reveal_secret::<u64>(&fixture.provider, fixture.binding(7, "card"), &envelope);
    assert!(
        matches!(as_number, Err(Error::SecretTampered)),
        "a foreign type does not decode"
    );
}

#[test]
fn rotation_keeps_the_commitment_and_retirement_refuses_the_old_key() {
    let fixture = Fixture::new();
    let binding = fixture.binding(7, "card");
    let first = fixture.seal("4111-1111");
    fixture
        .provider
        .activate_version(KeyVersion::new(2), [9; 32])
        .unwrap();
    let second = rotate_secret(&fixture.provider, binding, &first, KeyVersion::new(2))
        .unwrap()
        .expect("a version-1 envelope rotates to version 2");
    assert_eq!(second.summary().digest(), first.summary().digest());
    assert_eq!(second.summary().key_version(), KeyVersion::new(2));
    assert_ne!(
        encode_column(&second).unwrap(),
        encode_column(&first).unwrap()
    );
    assert_eq!(
        rotate_secret(&fixture.provider, binding, &second, KeyVersion::new(2)),
        Ok(None)
    );
    fixture.provider.retire_version(KeyVersion::new(1)).unwrap();
    assert_eq!(
        fixture.reveal(&first, binding),
        Err(Error::KeyVersionRetired)
    );
    assert_eq!(fixture.reveal(&second, binding), Ok("4111-1111".to_owned()));
    let wrong_binding = rotate_secret(
        &fixture.provider,
        fixture.binding(8, "card"),
        &second,
        KeyVersion::new(2),
    );
    assert_eq!(wrong_binding, Err(Error::SecretTampered));
}

#[test]
fn commitments_are_salted_so_equal_plaintexts_do_not_match() {
    let fixture = Fixture::new();
    let (a, b) = (fixture.seal("same"), fixture.seal("same"));
    assert_ne!(a.summary().digest(), b.summary().digest());
}

#[test]
fn an_envelope_round_trips_its_column_bytes_and_never_prints_plaintext() {
    let fixture = Fixture::new();
    let envelope = fixture.seal("hunter2");
    let bytes = encode_column(&envelope).unwrap();
    let decoded: SecretEnvelope = decode_admitted(bytes.as_bytes(), DecodeBudget::STORED).unwrap();
    assert_eq!(
        fixture.reveal(&decoded, fixture.binding(7, "card")),
        Ok("hunter2".to_owned())
    );
    let field = SecretField::<String>::from_envelope(&envelope);
    assert_eq!(field.summary(), envelope.summary());
    let revealed =
        reveal_secret::<String>(&fixture.provider, fixture.binding(7, "card"), &envelope).unwrap();
    let input = SecretInput::new(&"hunter2".to_owned()).unwrap();
    for printed in [
        format!("{envelope:?}"),
        format!("{field:?}"),
        format!("{revealed:?}"),
        format!("{input:?}"),
    ] {
        assert!(!printed.contains("hunter2"), "{printed}");
    }
    let mut tampered = bytes.into_vec();
    let last = tampered.len() - 1;
    tampered[last] ^= 1;
    if let Ok(envelope) = decode_admitted::<SecretEnvelope>(&tampered, DecodeBudget::STORED) {
        assert_eq!(
            fixture.reveal(&envelope, fixture.binding(7, "card")),
            Err(Error::SecretTampered)
        );
    }
}

#[test]
fn associated_data_matches_the_lean_conformance_vector() {
    let scope = KmsScope::new("s").unwrap();
    let binding = SecretBinding {
        home: HomeId::from_bytes([3; 16]),
        entity: EntityId::new(TableId::new(6), 7, 8),
        aspect: "A",
        field: "F",
        scope: &scope,
    };
    let lean = include_str!("../../../../proofs/lean/secret_custody/SecretEnvelopeRedaction.lean");
    let expected = conformance_vector(lean, "associatedDataVector");
    let production = binding.associated_data(CipherSuite::XChaCha20Poly1305, KeyVersion::new(2));
    assert_eq!(production, expected);
}

/// The byte list `#[ .. ]` the Lean file defines as `name`.
fn conformance_vector(lean: &str, name: &str) -> Vec<u8> {
    let start = lean
        .find(&format!("def {name}"))
        .expect("the Lean file defines the vector");
    let open = start + lean[start..].find("#[").expect("a byte list") + 2;
    let close = open + lean[open..].find(']').expect("a closed byte list");
    lean[open..close]
        .split(',')
        .map(|byte| byte.trim().parse::<u8>().expect("a decimal byte"))
        .collect()
}
