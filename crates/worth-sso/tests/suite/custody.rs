use super::fixture::*;
use worth_query_decl::lowering::TableId;
use worth_query_decl::EntityId;
use worth_query_host::{HomeId, KmsScope};
use worth_query_open::LocalKmsProvider;
use worth_sso::*;
use worth_value::{
    encode_column, rotate_secret, Error as ValueError, KeyVersion, MasterKey, SecretBinding,
    SecretEnvelope,
};

/// The seed of RFC 8032's first Ed25519 test.
const ED25519_SEED: [u8; 32] = [
    0x9d, 0x61, 0xb1, 0x9d, 0xef, 0xfd, 0x5a, 0x60, 0xba, 0x84, 0x4a, 0xf4, 0x92, 0xec, 0x2c, 0xc4,
    0x44, 0x49, 0xc5, 0x69, 0x7b, 0x32, 0x69, 0x19, 0x70, 0x3b, 0xac, 0x03, 0x1c, 0xae, 0x7f, 0x60,
];

/// The seed RFC 9881 publishes its example ML-DSA-65 key for, then
/// [`ED25519_SEED`].
fn published_seeds() -> [u8; 64] {
    let mut seeds = [0; 64];
    let ml_dsa_65 = 0..32_u8;
    for (slot, byte) in seeds.iter_mut().zip(ml_dsa_65.chain(ED25519_SEED)) {
        *slot = byte;
    }
    seeds
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn refusal(opened: Result<HybridSigningKey, Error>) -> Test<ValueError> {
    match opened {
        Err(Error::Custody(error)) => Ok(error),
        other => Err(format!("custody did not refuse: {other:?}").into()),
    }
}

#[test]
fn published_seeds_expand_to_their_published_public_keys() -> Test {
    let custody = Custody::drawing(published_seeds())?;
    let (key, _) = HybridSigningKey::create(&custody, custody.binding())?;
    let public = key.verifying_key();
    let (start, rest) = public.ml_dsa_65().split_at(32);
    assert_eq!(public.ml_dsa_65().len(), 1952);
    assert_eq!(
        hex(start),
        "48683d91978e31eb3dddb8b0473482d2b88a5f625949fd8f58a561e696bd4c27"
    );
    assert_eq!(
        hex(rest.split_at(rest.len() - 32).1),
        "ad18bd13fca55059dd9b185f79f9c47196a4e81b2104bc460a051e02f2e8444f"
    );
    assert_eq!(
        hex(public.ed25519()),
        "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a"
    );
    Ok(())
}

#[test]
fn a_sealed_key_reopens_as_the_same_signer() -> Test {
    let custody = Custody::new()?;
    let (key, sealed) = HybridSigningKey::create(&custody, custody.binding())?;
    let (other, _) = HybridSigningKey::create(&custody, custody.binding())?;
    assert_ne!(key.key_id(), other.key_id());
    let reopened = HybridSigningKey::open(&custody, custody.binding(), &sealed)?;
    assert_eq!(reopened.key_id(), key.key_id());
    let (was, is) = (key.verifying_key(), reopened.verifying_key());
    assert_eq!(
        (was.ml_dsa_65(), was.ed25519()),
        (is.ml_dsa_65(), is.ed25519())
    );
    Ok(())
}

#[test]
fn sealed_seeds_open_only_where_they_were_sealed() -> Test {
    let custody = Custody::new()?;
    let here = custody.binding();
    let (_, sealed) = HybridSigningKey::create(&custody, here)?;
    let elsewhere = KmsScope::new("worth.sso.refresh")?;
    for binding in [
        SecretBinding {
            scope: &elsewhere,
            ..here
        },
        SecretBinding {
            home: HomeId::from_bytes([2; 16]),
            ..here
        },
        SecretBinding {
            entity: EntityId::new(TableId::new(3), 5, 2),
            ..here
        },
        SecretBinding {
            aspect: "profile",
            ..here
        },
        SecretBinding {
            field: "note",
            ..here
        },
    ] {
        let error = refusal(HybridSigningKey::open(&custody, binding, &sealed))?;
        assert!(
            matches!(
                error,
                ValueError::KeyScopeDenied | ValueError::SecretTampered
            ),
            "{binding:?}: {error:?}"
        );
    }
    let stranger = LocalKmsProvider::from_master_key(MasterKey::hybrid([8; 32]));
    refusal(HybridSigningKey::open(&stranger, here, &sealed))?;
    Ok(())
}

#[test]
fn a_tampered_envelope_never_opens() -> Test {
    let custody = Custody::new()?;
    let (_, sealed) = HybridSigningKey::create(&custody, custody.binding())?;
    let bytes = encode_column(&sealed)?.into_vec();
    let reopen = |bytes: &[u8]| -> Test<Option<HybridSigningKey>> {
        let budget = worth_value::DecodeBudget::STORED;
        match worth_value::decode_admitted::<SecretEnvelope>(bytes, budget) {
            Ok(sealed) => Ok(HybridSigningKey::open(&custody, custody.binding(), &sealed).ok()),
            Err(_) => Ok(None),
        }
    };
    assert!(reopen(&bytes)?.is_some());
    for index in 0..bytes.len() {
        assert!(reopen(&flip(&bytes, index)?)?.is_none(), "byte {index}");
    }
    Ok(())
}

#[test]
fn rewrapped_seeds_outlive_the_master_key_that_first_sealed_them() -> Test {
    let custody = Custody::new()?;
    let (key, first) = HybridSigningKey::create(&custody, custody.binding())?;
    let next = KeyVersion::new(2);
    custody
        .kms
        .activate_version(next, MasterKey::hybrid([9; 32]))?;
    let rewrapped =
        rotate_secret(&custody, custody.binding(), &first, next)?.ok_or("already current")?;
    custody.kms.retire_version(KeyVersion::new(1))?;
    let opened = HybridSigningKey::open(&custody, custody.binding(), &rewrapped)?;
    assert_eq!(opened.key_id(), key.key_id());
    assert_eq!(
        refusal(HybridSigningKey::open(&custody, custody.binding(), &first))?,
        ValueError::KeyVersionRetired
    );
    Ok(())
}

#[test]
fn seeds_appear_in_neither_the_envelope_nor_any_debug_output() -> Test {
    let seeds = published_seeds();
    let custody = Custody::drawing(seeds)?;
    let (key, sealed) = HybridSigningKey::create(&custody, custody.binding())?;
    let stored = encode_column(&sealed)?.into_vec();
    let id = key.key_id();
    let shown = format!("{key:?}");
    assert_eq!(
        shown,
        format!("HybridSigningKey {{ key_id: KeyId({id}), .. }}")
    );
    let idp = Idp::drawing(seeds)?;
    assert_eq!(idp.idp.ring().active_key()?, id);
    let (ring, verifier) = (idp.idp.ring(), idp.tokens());
    let shown = format!("{sealed:?}{ring:?}{verifier:?}");
    for seed in seeds.chunks(32) {
        // Any eight consecutive seed bytes would be a leak.
        for window in seed.windows(8) {
            assert!(!stored.windows(8).any(|bytes| bytes == window));
            assert!(!shown.contains(&hex(window)));
            assert!(!shown.contains(&format!("{window:?}").replace(['[', ']'], "")));
        }
    }
    Ok(())
}
