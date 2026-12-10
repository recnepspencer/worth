//! The master keys a local provider wraps data keys under: a symmetric key,
//! or an X-Wing (X25519 + ML-KEM-768) hybrid post-quantum key pair.

use std::fmt;

use chacha20poly1305::aead::{AeadInPlace, KeyInit};
use chacha20poly1305::{Tag, XChaCha20Poly1305};
use worth_id::{Derivation, Domain};
use x_wing::{
    Ciphertext, Decapsulate, DecapsulationKey, Decapsulator, EncapsulationKey, KeyExport,
};
use zeroize::Zeroizing;

use super::{DataKey, KeyVersion, KmsScope};
use crate::Error;

/// Randomness one wrap consumes: a symmetric nonce, or X-Wing's
/// encapsulation randomness.
pub(super) const WRAP_ENTROPY: usize = x_wing::ENCAPSULATION_RANDOMNESS_SIZE;
const NONCE: usize = 24;
const KEY: usize = 32;
const TAG: usize = 16;
const KEM_CIPHERTEXT: usize = x_wing::CIPHERTEXT_SIZE;

/// One key version's master key.
///
/// A hybrid key pair wraps each data key under a fresh X-Wing encapsulation,
/// so a recorded wrapped key stays sealed against a future quantum adversary
/// unless both X25519 and ML-KEM-768 fall. A seal-only master holds just the
/// encapsulation key: it wraps, and refuses to unwrap.
pub struct MasterKey(Kind);

enum Kind {
    Symmetric(DataKey),
    Hybrid(Box<DecapsulationKey>),
    SealOnly(Box<EncapsulationKey>),
}

impl MasterKey {
    /// A 256-bit symmetric key wrapping with XChaCha20-Poly1305.
    pub fn symmetric(key: [u8; 32]) -> Self {
        Self(Kind::Symmetric(DataKey::from_bytes(key)))
    }

    /// The X-Wing key pair expanded from a 32-byte decapsulation seed.
    pub fn hybrid(seed: [u8; 32]) -> Self {
        Self(Kind::Hybrid(Box::new(DecapsulationKey::from(seed))))
    }

    /// The X-Wing encapsulation key `public` encodes, sealing only.
    pub fn seal_only(public: &[u8]) -> Result<Self, Error> {
        let key = EncapsulationKey::try_from(public).map_err(|_| Error::InvalidKey {
            what: "X-Wing encapsulation key",
        })?;
        Ok(Self(Kind::SealOnly(Box::new(key))))
    }

    /// The encapsulation key a hybrid or seal-only master shares with
    /// sealers; a symmetric key has none.
    pub fn encapsulation_key(&self) -> Option<Vec<u8>> {
        match &self.0 {
            Kind::Symmetric(_) => None,
            Kind::Hybrid(pair) => Some(pair.encapsulation_key().to_bytes().to_vec()),
            Kind::SealOnly(public) => Some(public.to_bytes().to_vec()),
        }
    }

    pub(super) fn wrap(
        &self,
        scope: &KmsScope,
        version: KeyVersion,
        key: &DataKey,
        entropy: &[u8; WRAP_ENTROPY],
    ) -> Result<Vec<u8>, Error> {
        let public = match &self.0 {
            Kind::Symmetric(master) => {
                let nonce = entropy
                    .first_chunk::<NONCE>()
                    .ok_or(Error::KeyUnavailable)?;
                let sealed = seal(master, nonce, &wrap_data(SYMMETRIC, scope, version), key)?;
                return Ok([nonce.as_slice(), &sealed].concat());
            }
            Kind::Hybrid(pair) => pair.encapsulation_key(),
            Kind::SealOnly(public) => public,
        };
        let (ciphertext, shared) = public.encapsulate_deterministic(entropy.into());
        let shared = Zeroizing::new(shared);
        let kek = key_encryption_key(&shared);
        let sealed = seal(&kek, &[0; NONCE], &wrap_data(HYBRID, scope, version), key)?;
        Ok([ciphertext.as_slice(), &sealed].concat())
    }

    pub(super) fn unwrap(
        &self,
        scope: &KmsScope,
        version: KeyVersion,
        wrapped: &[u8],
    ) -> Result<DataKey, Error> {
        match &self.0 {
            Kind::Symmetric(master) => {
                let (nonce, sealed) = wrapped
                    .split_first_chunk::<NONCE>()
                    .ok_or(Error::SecretTampered)?;
                open(master, nonce, &wrap_data(SYMMETRIC, scope, version), sealed)
            }
            Kind::Hybrid(pair) => {
                let (ciphertext, sealed) = wrapped
                    .split_first_chunk::<KEM_CIPHERTEXT>()
                    .ok_or(Error::SecretTampered)?;
                let shared = Zeroizing::new(pair.decapsulate(&Ciphertext::from(*ciphertext)));
                let kek = key_encryption_key(&shared);
                open(
                    &kek,
                    &[0; NONCE],
                    &wrap_data(HYBRID, scope, version),
                    sealed,
                )
            }
            Kind::SealOnly(_) => Err(Error::KeyScopeDenied),
        }
    }
}

impl From<[u8; 32]> for MasterKey {
    fn from(key: [u8; 32]) -> Self {
        Self::symmetric(key)
    }
}

impl fmt::Debug for MasterKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self.0 {
            Kind::Symmetric(_) => "MasterKey::Symmetric([redacted])",
            Kind::Hybrid(_) => "MasterKey::Hybrid([redacted])",
            Kind::SealOnly(_) => "MasterKey::SealOnly",
        })
    }
}

const SYMMETRIC: &[u8] = b"worth.secret.dek-wrap.v1\0";
const HYBRID: &[u8] = b"worth.secret.dek-wrap.x-wing.v1\0";

fn wrap_data(label: &[u8], scope: &KmsScope, version: KeyVersion) -> Vec<u8> {
    let mut data = label.to_vec();
    data.extend_from_slice(&version.get().to_le_bytes());
    data.extend_from_slice(scope.as_str().as_bytes());
    data
}

/// A single-use key-encryption key: one encapsulation's shared secret,
/// domain-separated, so its all-zero nonce never repeats under one key.
fn key_encryption_key(shared: &[u8]) -> DataKey {
    let kek = Zeroizing::new(
        Derivation::new(Domain::SecretKeyWrap)
            .fixed(shared)
            .finish(),
    );
    DataKey::from_bytes(*kek)
}

/// `nonce`-sealed `key`: its 32 encrypted bytes and tag.
fn seal(
    master: &DataKey,
    nonce: &[u8; NONCE],
    data: &[u8],
    key: &DataKey,
) -> Result<Vec<u8>, Error> {
    let mut body = Zeroizing::new(*key.expose());
    let tag = XChaCha20Poly1305::new(master.expose().into())
        .encrypt_in_place_detached(nonce.into(), data, body.as_mut())
        .map_err(|_| Error::KeyUnavailable)?;
    Ok([body.as_slice(), tag.as_slice()].concat())
}

fn open(
    master: &DataKey,
    nonce: &[u8; NONCE],
    data: &[u8],
    sealed: &[u8],
) -> Result<DataKey, Error> {
    let (encrypted, tag) = sealed
        .split_last_chunk::<TAG>()
        .ok_or(Error::SecretTampered)?;
    let mut key =
        Zeroizing::new(<[u8; KEY]>::try_from(encrypted).map_err(|_| Error::SecretTampered)?);
    XChaCha20Poly1305::new(master.expose().into())
        .decrypt_in_place_detached(nonce.into(), data, key.as_mut(), &Tag::from(*tag))
        .map_err(|_| Error::SecretTampered)?;
    Ok(DataKey::from_bytes(*key))
}
