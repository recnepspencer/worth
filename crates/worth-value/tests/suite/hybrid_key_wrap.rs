//! X-Wing (X25519 + ML-KEM-768) hybrid post-quantum wrapping of data keys:
//! round trips, refuses a foreign key pair and any tampered byte, and lets a
//! seal-only provider seal what only the key pair's holder can reveal.
use worth_id::{EntityId, HomeId, TableId};
use worth_value::{
    reveal_secret, rotate_secret, seal_secret, DataKey, Error, KeyProvider, KeyVersion, KmsScope,
    LocalKmsProvider, MasterKey, SecretBinding, SecretEnvelope, SecretInput,
};

const SEED: [u8; 32] = [4; 32];
const V1: KeyVersion = KeyVersion::new(1);
/// An X-Wing ciphertext, then the 32-byte data key and its 16-byte tag.
const KEM_CIPHERTEXT: usize = 1120;
const WRAPPED: usize = KEM_CIPHERTEXT + 32 + 16;

fn scope() -> KmsScope {
    KmsScope::new("tenant-a").unwrap()
}

fn binding(scope: &KmsScope) -> SecretBinding<'_> {
    SecretBinding {
        home: HomeId::from_bytes([3; 16]),
        entity: EntityId::new(TableId::new(6), 7, 1),
        aspect: "payments",
        field: "card",
        scope,
    }
}

fn hybrid(seed: [u8; 32]) -> LocalKmsProvider {
    LocalKmsProvider::from_master_key(MasterKey::hybrid(seed))
}

fn seal(provider: &LocalKmsProvider, scope: &KmsScope) -> SecretEnvelope {
    let input = SecretInput::new(&"4111-1111".to_owned()).unwrap();
    seal_secret(provider, binding(scope), &input).unwrap()
}

fn reveal(provider: &LocalKmsProvider, envelope: &SecretEnvelope) -> Result<String, Error> {
    let scope = envelope.summary().scope().clone();
    reveal_secret::<String>(provider, binding(&scope), envelope)
        .map(|secret| secret.expose().clone())
}

#[test]
fn a_hybrid_wrapped_data_key_round_trips_under_a_fresh_encapsulation() {
    let (provider, scope) = (hybrid(SEED), scope());
    let key = DataKey::from_bytes([9; 32]);
    let first = provider.wrap_key(&scope, V1, &key).unwrap();
    let second = provider.wrap_key(&scope, V1, &key).unwrap();
    assert_eq!(first.len(), WRAPPED);
    assert_ne!(first, second, "every wrap encapsulates afresh");
    for wrapped in [&first, &second] {
        let unwrapped = provider.unwrap_key(&scope, V1, wrapped).unwrap();
        assert_eq!(unwrapped.expose(), key.expose());
    }
    assert_eq!(
        reveal(&provider, &seal(&provider, &scope)),
        Ok("4111-1111".to_owned())
    );
}

#[test]
fn a_foreign_key_pair_or_binding_cannot_unwrap() {
    let (provider, scope) = (hybrid(SEED), scope());
    let wrapped = provider
        .wrap_key(&scope, V1, &DataKey::from_bytes([9; 32]))
        .unwrap();
    let stranger = hybrid([5; 32]);
    assert!(matches!(
        stranger.unwrap_key(&scope, V1, &wrapped),
        Err(Error::SecretTampered)
    ));
    let symmetric = LocalKmsProvider::from_master_key(SEED);
    assert!(matches!(
        symmetric.unwrap_key(&scope, V1, &wrapped),
        Err(Error::SecretTampered)
    ));
    let other_scope = KmsScope::new("tenant-b").unwrap();
    assert!(matches!(
        provider.unwrap_key(&other_scope, V1, &wrapped),
        Err(Error::SecretTampered)
    ));
    assert_eq!(
        reveal(&stranger, &seal(&provider, &scope)),
        Err(Error::SecretTampered)
    );
}

#[test]
fn every_tampered_or_truncated_wrapped_key_is_refused() {
    let (provider, scope) = (hybrid(SEED), scope());
    let wrapped = provider
        .wrap_key(&scope, V1, &DataKey::from_bytes([9; 32]))
        .unwrap();
    for at in [0, KEM_CIPHERTEXT - 1, KEM_CIPHERTEXT, WRAPPED - 1] {
        let mut tampered = wrapped.clone();
        tampered[at] ^= 1;
        assert!(
            matches!(
                provider.unwrap_key(&scope, V1, &tampered),
                Err(Error::SecretTampered)
            ),
            "byte {at}"
        );
    }
    for length in [0, KEM_CIPHERTEXT, WRAPPED - 1] {
        assert!(
            matches!(
                provider.unwrap_key(&scope, V1, &wrapped[..length]),
                Err(Error::SecretTampered)
            ),
            "length {length}"
        );
    }
}

#[test]
fn a_seal_only_provider_seals_what_only_the_key_pair_reveals() {
    let (holder, scope) = (hybrid(SEED), scope());
    let public = holder
        .encapsulation_key(V1)
        .unwrap()
        .expect("a hybrid version");
    let writer = LocalKmsProvider::from_master_key(MasterKey::seal_only(&public).unwrap());
    assert_eq!(writer.encapsulation_key(V1), Ok(Some(public)));
    let envelope = seal(&writer, &scope);
    assert_eq!(reveal(&writer, &envelope), Err(Error::KeyScopeDenied));
    assert_eq!(reveal(&holder, &envelope), Ok("4111-1111".to_owned()));
    assert!(matches!(
        MasterKey::seal_only(&[0; 32]),
        Err(Error::InvalidKey { .. })
    ));
    let symmetric = LocalKmsProvider::from_master_key(SEED);
    assert_eq!(symmetric.encapsulation_key(V1), Ok(None));
}

#[test]
fn rotation_moves_a_symmetric_envelope_onto_a_hybrid_version() {
    let scope = scope();
    let provider = LocalKmsProvider::from_master_key([7; 32]);
    let symmetric = seal(&provider, &scope);
    let v2 = KeyVersion::new(2);
    provider
        .activate_version(v2, MasterKey::hybrid(SEED))
        .unwrap();
    let rotated = rotate_secret(&provider, binding(&scope), &symmetric, v2)
        .unwrap()
        .expect("a version-1 envelope rotates");
    provider.retire_version(V1).unwrap();
    assert_eq!(reveal(&provider, &symmetric), Err(Error::KeyVersionRetired));
    assert_eq!(reveal(&provider, &rotated), Ok("4111-1111".to_owned()));
    assert_eq!(rotated.summary().digest(), symmetric.summary().digest());
}
