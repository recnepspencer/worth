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

/// A data key of `[9; 32]` wrapped under `MasterKey::hybrid(SEED)` for scope
/// `tenant-a` at version 1, recorded once. Stored hybrid secrets outlive any
/// one build: a dependency update that changes X-Wing key expansion, its
/// combiner, or this crate's key-encryption-key derivation fails here
/// instead of stranding every recorded wrapped key.
const KNOWN_ANSWER: [&str; 25] = [
    "31b51aeffb1968dda2ebd30ee2aec22eee6d16aa4c2cae425e67fe09d14d48daee9dec5fb25acf8894f6947a61906757",
    "cc4899dbe4253f09641591bab36a12d398a1805179cd90c3eb994761a70ff16ab8451f3a3eba9bf4bbcaee24b22b8f25",
    "3e2e095bdbf8d3b9197e9a37b85c4644998a08b0f79634a2e8ceb0cbf1a05e74f4252352a96fc1814e4411a43a8547d5",
    "aa23914660511fbb106c27c60eb433fea9f39ce158c23105724eac51201bf5fb80142995a0f1989cfdaf6241bc7de5e4",
    "e6fb770f233d146cb739b579583e476102669c463cdbb74ed7df8d2d04391220bbec73feb5380e8640ba8c2a0f00b232",
    "4968596132468a63afd6eb121c536295f7cb98e3bef4bd16c8977f5eb95a0e4f76cedfc98d476eec2a83d9506bafb954",
    "f31ad76845718230d02cd63921b481d193d302df6b2df10dfe18b7d63590e2cf4b4202e2cbca9c99f382c13dc6135cc7",
    "5910aed528a62d316e73c55beaa6e3c187414aa24577ac71168b387c5b515ace9c3193e1868ea18b5005f3d90863dc14",
    "0560007f7e8006a83aa46bf1706fb70b0fe41fc1c27c1900a7c4a3d87611cf32f2c9405b2053ea890903f64c61c31602",
    "c13c0c0a7a3786125318ebb1de7d2cb4047da18193a940ede9f7f107170ffb78b51eaff7f1bc6e035d9ad50fdb79af2e",
    "28c73ffe65de37e9327aba261b8687bba92644f1beef6c133c47a10171457c65a46b7f34b7e910188d545e8e255d7e1f",
    "91d5f53a266db5bf8de5137f8f1e9245d2595f2daf0a03a3b0b20c64f2701d4112817fa3336dca9cc7b6c0e219e01a1d",
    "f4859f26212d32a08de4c4e0fbd903b9caa5f5854d1ca855566bfc226cc76ecd6ba204a5353f63fcf90214c27bb2caa1",
    "aa1929df37a9869eb099c45861943ea8ba67bf6b051ff10da2bc4214cf5c99074ff5cf5fbf27a62f42a000c833870cc4",
    "945417c52f558d4b218af6a8bf051744cdb1d8b8214e24575be87f4da457ba85a3765eb6b6ebe7130c5ec546660f8843",
    "84e158f0e510a800f32bca2ac57de102c9cbfe2d00beed421baed70bd8d9d42c4580e14a58bb06e79a0d993a738f0295",
    "8af726bb3d18101dd0dc7d6c2a0650092d67c82fbb70ed02d6dbbc0dc13f9d249333b161fc00de72f0bcf2f1b504abfa",
    "77fba5022a8a26b4e21ebfd37745104878e72a056b3307218571536866dcb0b60a69f009496b7ad7b3f0b1448c86c122",
    "9b96a39018c745602748c8434be2af1586593070939277b1deb3904db9c49bb24e6447f305ddbd6b8f424492f6fd4d93",
    "9c6652cd1705a2848a74edc6328dec234699282871e59c3ab65dbbde480e85d0256ca5964b17bcca6c7b776e311c9494",
    "821710cd959b56b38a393828a8dca533e3d8c2a5d8945a3a50f7eae82927d320112d42c02f19eb0bbe777decd0b98f2d",
    "8b520bec69351b1ae1621c8c3e3e10ace8d33d859ac84b26b603077bb70902d309c26e21f9dc036c5e091a2b9ff3ceb6",
    "fe3ccdd1e252d232c909b1bb13af06fdafdc67982b862c7912b7a3d0b08e4e3ecd0b5b277d99146597bba9eecb3abfc7",
    "f3f3950359a10210d9116189a73f003845892a404c6955fa9f2ec935ea0c1892cbfd7e0283cd8eb10d1e23c16350c385",
    "980dc5db25a0b79c6185dad787ce6330",
];

#[test]
fn a_recorded_hybrid_wrapped_key_still_unwraps_to_its_data_key() {
    let wrapped: Vec<u8> = KNOWN_ANSWER
        .concat()
        .as_bytes()
        .chunks(2)
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
        .collect();
    assert_eq!(wrapped.len(), WRAPPED);
    let unwrapped = hybrid(SEED).unwrap_key(&scope(), V1, &wrapped).unwrap();
    assert_eq!(unwrapped.expose(), &[9; 32]);
}
