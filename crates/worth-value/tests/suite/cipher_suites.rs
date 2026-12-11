//! Cipher suites: each envelope records the AEAD it was sealed with, opens
//! only under it, and its column bytes are a bijection over known suites.
use worth_id::{EntityId, HomeId, TableId};
use worth_value::{
    decode_admitted, encode_column, reveal_secret, rotate_secret, seal_secret, CipherSuite,
    DecodeBudget, Error, KeyVersion, KmsScope, LocalKmsProvider, SecretBinding, SecretEnvelope,
    SecretInput,
};

const MASTER: [u8; 32] = [7; 32];

fn scope() -> KmsScope {
    KmsScope::new("tenant-a").unwrap()
}

fn binding(scope: &KmsScope, slot: u64) -> SecretBinding<'_> {
    SecretBinding {
        home: HomeId::from_bytes([3; 16]),
        entity: EntityId::new(TableId::new(6), slot, 1),
        aspect: "payments",
        field: "card",
        scope,
    }
}

fn seal(provider: &LocalKmsProvider, scope: &KmsScope, text: &str) -> SecretEnvelope {
    let input = SecretInput::new(&text.to_owned()).unwrap();
    seal_secret(provider, binding(scope, 7), &input).unwrap()
}

fn reveal(
    provider: &LocalKmsProvider,
    envelope: &SecretEnvelope,
    binding: SecretBinding<'_>,
) -> Result<String, Error> {
    reveal_secret::<String>(provider, binding, envelope).map(|secret| secret.expose().clone())
}

/// The offset of the suite tag in an envelope's column bytes: the wire tag,
/// digest, key version and length-prefixed scope precede it.
fn suite_offset(scope: &KmsScope) -> usize {
    8 + 32 + 4 + 4 + scope.as_str().len()
}

#[test]
fn each_suite_seals_records_and_reveals_only_at_its_binding() {
    let scope = scope();
    for suite in [CipherSuite::XChaCha20Poly1305, CipherSuite::Aes256Gcm] {
        let provider = LocalKmsProvider::from_master_key(MASTER).with_payload_suite(suite);
        let envelope = seal(&provider, &scope, "4111-1111");
        assert_eq!(envelope.suite(), suite);
        let bytes = encode_column(&envelope).unwrap();
        assert_eq!(bytes.as_bytes()[suite_offset(&scope)], suite.tag());
        let decoded: SecretEnvelope =
            decode_admitted(bytes.as_bytes(), DecodeBudget::STORED).unwrap();
        assert_eq!(decoded, envelope);
        assert_eq!(encode_column(&decoded).unwrap(), bytes);
        assert_eq!(
            reveal(&provider, &decoded, binding(&scope, 7)),
            Ok("4111-1111".to_owned())
        );
        assert_eq!(
            reveal(&provider, &decoded, binding(&scope, 8)),
            Err(Error::SecretTampered)
        );
    }
}

#[test]
fn decoding_refuses_unknown_suite_tags_and_foreign_nonce_widths() {
    let scope = scope();
    let provider = LocalKmsProvider::from_master_key(MASTER);
    let bytes = encode_column(&seal(&provider, &scope, "hunter2")).unwrap();
    let at = suite_offset(&scope);
    for unknown in [0, 3, 0xFF] {
        let mut forged = bytes.as_bytes().to_vec();
        forged[at] = unknown;
        assert_eq!(
            decode_admitted::<SecretEnvelope>(&forged, DecodeBudget::STORED),
            Err(Error::UnknownTag {
                tag: u16::from(unknown)
            })
        );
    }
    let mut relabelled = bytes.as_bytes().to_vec();
    relabelled[at] = CipherSuite::Aes256Gcm.tag();
    assert_eq!(
        decode_admitted::<SecretEnvelope>(&relabelled, DecodeBudget::STORED),
        Err(Error::SecretTampered),
        "a 24-byte XChaCha nonce is not an AES-GCM envelope"
    );
}

#[test]
fn tampered_aes_gcm_ciphertext_is_refused() {
    let scope = scope();
    let provider =
        LocalKmsProvider::from_master_key(MASTER).with_payload_suite(CipherSuite::Aes256Gcm);
    let mut bytes = encode_column(&seal(&provider, &scope, "hunter2"))
        .unwrap()
        .into_vec();
    let last = bytes.len() - 1;
    bytes[last] ^= 1;
    let tampered: SecretEnvelope = decode_admitted(&bytes, DecodeBudget::STORED).unwrap();
    assert_eq!(
        reveal(&provider, &tampered, binding(&scope, 7)),
        Err(Error::SecretTampered)
    );
}

#[test]
fn switching_the_payload_suite_keeps_old_envelopes_and_their_rotations_readable() {
    let scope = scope();
    let old = LocalKmsProvider::from_master_key(MASTER);
    let sealed_with_xchacha = seal(&old, &scope, "4111-1111");
    let switched =
        LocalKmsProvider::from_master_key(MASTER).with_payload_suite(CipherSuite::Aes256Gcm);
    assert_eq!(
        reveal(&switched, &sealed_with_xchacha, binding(&scope, 7)),
        Ok("4111-1111".to_owned())
    );
    switched
        .activate_version(KeyVersion::new(2), [8; 32])
        .unwrap();
    let rotated = rotate_secret(
        &switched,
        binding(&scope, 7),
        &sealed_with_xchacha,
        KeyVersion::new(2),
    )
    .unwrap()
    .expect("a version-1 envelope rotates");
    assert_eq!(rotated.suite(), CipherSuite::XChaCha20Poly1305);
    assert_eq!(
        reveal(&switched, &rotated, binding(&scope, 7)),
        Ok("4111-1111".to_owned())
    );
}

#[test]
fn associated_data_separates_suites() {
    let scope = scope();
    let binding = binding(&scope, 7);
    let version = KeyVersion::new(1);
    let xchacha = binding.associated_data(CipherSuite::XChaCha20Poly1305, version);
    let aes = binding.associated_data(CipherSuite::Aes256Gcm, version);
    assert_ne!(xchacha, aes);
    assert_eq!(xchacha.len(), aes.len());
}

/// `bytes` relabelled as `suite`, its nonce cut or zero-padded to that
/// suite's width, so the forgery decodes and only opening can refuse it.
fn relabel(bytes: &[u8], scope: &KmsScope, suite: CipherSuite) -> Vec<u8> {
    let at = suite_offset(scope);
    let wrapped = u32::from_le_bytes(bytes[at + 1..at + 5].try_into().unwrap()) as usize;
    let nonce_at = at + 5 + wrapped;
    let width = u32::from_le_bytes(bytes[nonce_at..nonce_at + 4].try_into().unwrap()) as usize;
    let mut nonce = bytes[nonce_at + 4..nonce_at + 4 + width].to_vec();
    nonce.resize(suite.nonce_len(), 0);
    let mut forged = bytes[..nonce_at].to_vec();
    forged[at] = suite.tag();
    forged.extend_from_slice(&(nonce.len() as u32).to_le_bytes());
    forged.extend_from_slice(&nonce);
    forged.extend_from_slice(&bytes[nonce_at + 4 + width..]);
    forged
}

#[test]
fn an_envelope_relabelled_as_the_other_suite_decodes_but_never_opens() {
    let scope = scope();
    for (sealed_with, forged_as) in [
        (CipherSuite::XChaCha20Poly1305, CipherSuite::Aes256Gcm),
        (CipherSuite::Aes256Gcm, CipherSuite::XChaCha20Poly1305),
    ] {
        let provider = LocalKmsProvider::from_master_key(MASTER).with_payload_suite(sealed_with);
        let bytes = encode_column(&seal(&provider, &scope, "4111-1111")).unwrap();
        let forged: SecretEnvelope = decode_admitted(
            &relabel(bytes.as_bytes(), &scope, forged_as),
            DecodeBudget::STORED,
        )
        .unwrap();
        assert_eq!(forged.suite(), forged_as);
        assert_eq!(
            reveal(&provider, &forged, binding(&scope, 7)),
            Err(Error::SecretTampered)
        );
    }
}
