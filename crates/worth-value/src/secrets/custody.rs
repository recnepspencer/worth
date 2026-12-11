//! Sealing, revealing and rotating one secret field.

use std::fmt;
use std::marker::PhantomData;

use worth_id::{EntityId, HomeId};
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

use super::cipher_suite::TAG_BYTES;
use super::envelope::{Sealed, SecretDigest};
use super::{CipherSuite, DataKey, KeyProvider, KeyVersion, KmsScope, SecretEnvelope};
use crate::codec::{decode_admitted, encode_column, DecodeBudget, WorthBinaryValue};
use crate::{Error, InlineBytes};

/// The exact field a sealed value is cryptographically bound to.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug)]
pub struct SecretBinding<'a> {
    pub home: HomeId,
    pub entity: EntityId,
    pub aspect: &'a str,
    pub field: &'a str,
    pub scope: &'a KmsScope,
}

impl SecretBinding<'_> {
    /// The AEAD associated data of a payload sealed with `suite` under key
    /// `version`: every coordinate is fixed-width or length-prefixed, so
    /// distinct bindings, suites or versions never share bytes.
    pub fn associated_data(self, suite: CipherSuite, version: KeyVersion) -> Vec<u8> {
        let mut data = b"worth.secret.envelope.v2\0".to_vec();
        data.push(suite.tag());
        data.extend_from_slice(&self.home.to_bytes());
        data.extend_from_slice(&self.entity.table().get().to_le_bytes());
        data.extend_from_slice(&self.entity.slot().to_le_bytes());
        data.extend_from_slice(&self.entity.generation().to_le_bytes());
        for name in [self.aspect, self.field, self.scope.as_str()] {
            data.extend_from_slice(&worth_id::usize_to_u64(name.len()).to_le_bytes());
            data.extend_from_slice(name.as_bytes());
        }
        data.extend_from_slice(&version.get().to_le_bytes());
        data
    }
}

/// A typed plaintext awaiting sealing; wiped on drop and never printed.
pub struct SecretInput<T> {
    plaintext: Zeroizing<Vec<u8>>,
    ty: PhantomData<fn() -> T>,
}

impl<T: WorthBinaryValue> SecretInput<T> {
    pub fn new(value: &T) -> Result<Self, Error> {
        Ok(Self {
            plaintext: Zeroizing::new(encode_column(value)?.into_vec()),
            ty: PhantomData,
        })
    }
}

impl<T> fmt::Debug for SecretInput<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SecretInput([redacted])")
    }
}

/// A revealed plaintext; wiped on drop and never printed.
pub struct RevealedSecret<T: Zeroize>(Zeroizing<T>);

impl<T: Zeroize> RevealedSecret<T> {
    pub fn expose(&self) -> &T {
        &self.0
    }
}

impl<T: Zeroize> ZeroizeOnDrop for RevealedSecret<T> {}

impl<T: Zeroize> fmt::Debug for RevealedSecret<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("RevealedSecret([redacted])")
    }
}

/// A data key wrapped before the record's identity is known, so provider
/// calls finish before the caller enters its commit.
pub struct PreparedSeal {
    scope: KmsScope,
    sealing: Sealing,
}

/// The suite, key version and data key (plain and wrapped) a seal uses.
struct Sealing {
    suite: CipherSuite,
    version: KeyVersion,
    key: DataKey,
    wrapped: InlineBytes,
}

impl PreparedSeal {
    pub fn prepare(provider: &dyn KeyProvider, scope: &KmsScope) -> Result<Self, Error> {
        let version = provider.active_version(scope)?;
        let suite = provider.payload_suite(scope)?;
        let mut key = Zeroizing::new([0; 32]);
        provider.fill_random(key.as_mut())?;
        let key = DataKey::from_bytes(*key);
        let wrapped = InlineBytes::try_new(provider.wrap_key(scope, version, &key)?)?;
        Ok(Self {
            scope: scope.clone(),
            sealing: Sealing {
                suite,
                version,
                key,
                wrapped,
            },
        })
    }

    /// Seals `input` at `binding`, drawing salt and nonce from `provider`.
    pub fn seal<T>(
        &self,
        provider: &dyn KeyProvider,
        binding: SecretBinding<'_>,
        input: &SecretInput<T>,
    ) -> Result<SecretEnvelope, Error> {
        if binding.scope != &self.scope {
            return Err(Error::KeyScopeDenied);
        }
        let mut salt = Zeroizing::new([0; 32]);
        provider.fill_random(salt.as_mut())?;
        let digest = SecretDigest::commit(&salt, &input.plaintext);
        let mut payload = Zeroizing::new([salt.as_slice(), &input.plaintext].concat());
        encrypt(provider, binding, &self.sealing, digest, &mut payload)
    }
}

/// Seals one field with a freshly wrapped data key.
pub fn seal_secret<T>(
    provider: &dyn KeyProvider,
    binding: SecretBinding<'_>,
    input: &SecretInput<T>,
) -> Result<SecretEnvelope, Error> {
    PreparedSeal::prepare(provider, binding.scope)?.seal(provider, binding, input)
}

/// Opens a field sealed at exactly `binding`. Callers establish read and
/// reveal authority before entering this cryptographic boundary.
pub fn reveal_secret<T: WorthBinaryValue + Zeroize>(
    provider: &dyn KeyProvider,
    binding: SecretBinding<'_>,
    envelope: &SecretEnvelope,
) -> Result<RevealedSecret<T>, Error> {
    let (_, payload) = open(provider, binding, envelope)?;
    // `open` admitted at least the 32-byte salt, so the `get` never misses.
    let plaintext = payload.get(32..).ok_or(Error::SecretTampered)?;
    let value =
        decode_admitted::<T>(plaintext, DecodeBudget::STORED).map_err(|_| Error::SecretTampered)?;
    Ok(RevealedSecret(Zeroizing::new(value)))
}

/// Rewraps the data key at `version` and reseals with a fresh nonce under
/// the envelope's own suite. The salt, and therefore the commitment, is
/// unchanged. Returns `None` when the envelope is already at `version`.
pub fn rotate_secret(
    provider: &dyn KeyProvider,
    binding: SecretBinding<'_>,
    envelope: &SecretEnvelope,
    version: KeyVersion,
) -> Result<Option<SecretEnvelope>, Error> {
    let (key, mut payload) = open(provider, binding, envelope)?;
    if envelope.summary().key_version() == version {
        return Ok(None);
    }
    let wrapped = InlineBytes::try_new(provider.wrap_key(binding.scope, version, &key)?)?;
    let sealing = Sealing {
        suite: envelope.suite(),
        version,
        key,
        wrapped,
    };
    let digest = envelope.summary().digest();
    encrypt(provider, binding, &sealing, digest, &mut payload).map(Some)
}

fn open(
    provider: &dyn KeyProvider,
    binding: SecretBinding<'_>,
    envelope: &SecretEnvelope,
) -> Result<(DataKey, Zeroizing<Vec<u8>>), Error> {
    let summary = envelope.summary();
    if summary.scope() != binding.scope {
        return Err(Error::SecretTampered);
    }
    let key = provider.unwrap_key(binding.scope, summary.key_version(), envelope.wrapped_key())?;
    let (ciphertext, tag) = envelope
        .ciphertext()
        .split_last_chunk::<TAG_BYTES>()
        .ok_or(Error::SecretTampered)?;
    let mut payload = Zeroizing::new(ciphertext.to_vec());
    let suite = envelope.suite();
    let associated = binding.associated_data(suite, summary.key_version());
    suite.open(
        key.expose(),
        envelope.nonce(),
        &associated,
        &mut payload,
        tag,
    )?;
    let (salt, plaintext) = payload
        .split_first_chunk::<32>()
        .ok_or(Error::SecretTampered)?;
    if SecretDigest::commit(salt, plaintext) != summary.digest() {
        return Err(Error::SecretTampered);
    }
    Ok((key, payload))
}

fn encrypt(
    provider: &dyn KeyProvider,
    binding: SecretBinding<'_>,
    sealing: &Sealing,
    digest: SecretDigest,
    payload: &mut [u8],
) -> Result<SecretEnvelope, Error> {
    let mut nonce = vec![0; sealing.suite.nonce_len()];
    provider.fill_random(&mut nonce)?;
    let associated = binding.associated_data(sealing.suite, sealing.version);
    let tag = sealing
        .suite
        .seal(sealing.key.expose(), &nonce, &associated, payload)?;
    let summary = SecretEnvelope::summary_parts(digest, sealing.version, binding.scope.clone());
    let sealed = Sealed {
        suite: sealing.suite,
        wrapped_key: sealing.wrapped.clone(),
        nonce: InlineBytes::try_new(nonce)?,
        ciphertext: InlineBytes::try_new([&*payload, tag.as_slice()].concat())?,
    };
    SecretEnvelope::new(summary, sealed)
}
