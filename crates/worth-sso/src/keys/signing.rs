use super::{seeds::Seeds, HybridVerifyingKey};
use crate::{key_id::KeyId, Error};
use aws_lc_rs::signature::{Ed25519KeyPair, KeyPair, PqdsaKeyPair, ML_DSA_65_SIGNING};
use std::fmt;
use worth_value::{
    reveal_secret, seal_secret, KeyProvider, SecretBinding, SecretEnvelope, SecretInput,
};

/// An ML-DSA-65 key and an Ed25519 key that always sign together.
///
/// Its seeds leave this type only as a [`SecretEnvelope`]: there is no
/// constructor from, or accessor to, unsealed key material.
pub struct HybridSigningKey {
    ml_dsa_65: PqdsaKeyPair,
    ed25519: Ed25519KeyPair,
    public: HybridVerifyingKey,
}

impl HybridSigningKey {
    /// Draws a new key from `provider`'s randomness and seals its seeds to
    /// `binding`. Store the envelope; the key itself is not exportable.
    pub fn create(
        provider: &dyn KeyProvider,
        binding: SecretBinding<'_>,
    ) -> Result<(Self, SecretEnvelope), Error> {
        let seeds = Seeds::draw(provider)?;
        let key = Self::expand(&seeds)?;
        let envelope = seal_secret(provider, binding, &SecretInput::new(&seeds)?)?;
        Ok((key, envelope))
    }

    /// Opens a key sealed by [`create`](Self::create), under the same binding.
    pub fn open(
        provider: &dyn KeyProvider,
        binding: SecretBinding<'_>,
        envelope: &SecretEnvelope,
    ) -> Result<Self, Error> {
        Self::expand(reveal_secret::<Seeds>(provider, binding, envelope)?.expose())
    }

    pub fn key_id(&self) -> KeyId {
        self.public.key_id()
    }

    pub fn verifying_key(&self) -> &HybridVerifyingKey {
        &self.public
    }

    fn expand(seeds: &Seeds) -> Result<Self, Error> {
        let (ml_dsa_65, ed25519) = seeds.halves();
        let ml_dsa_65 = PqdsaKeyPair::from_seed(&ML_DSA_65_SIGNING, ml_dsa_65).map_err(|_| {
            Error::KeyRejected {
                algorithm: "ML-DSA-65",
            }
        })?;
        let ed25519 =
            Ed25519KeyPair::from_seed_unchecked(ed25519).map_err(|_| Error::KeyRejected {
                algorithm: "Ed25519",
            })?;
        let public = HybridVerifyingKey::new(
            ml_dsa_65.public_key().as_ref(),
            ed25519.public_key().as_ref(),
        )?;
        Ok(Self {
            ml_dsa_65,
            ed25519,
            public,
        })
    }

    /// Both halves' signature of `message` in an application's `domain`,
    /// such as `b"acme.lease.v1\0"`: one label outside `worth.sso.`, ending
    /// in its only NUL. [`HybridVerifyingKey::verify_in_domain`] checks it.
    pub fn sign_in_domain(&self, domain: &[u8], message: &[u8]) -> Result<Vec<u8>, Error> {
        self.sign(&super::in_domain(domain, message)?)
    }

    /// The ML-DSA-65 signature of `message` followed by the Ed25519 one.
    pub(crate) fn sign(&self, message: &[u8]) -> Result<Vec<u8>, Error> {
        let mut signature = vec![0; ML_DSA_65_SIGNING.signature_len()];
        let written = self
            .ml_dsa_65
            .sign(message, &mut signature)
            .map_err(|_| Error::SigningFailed)?;
        signature.truncate(written);
        let ed25519 = self
            .ed25519
            .try_sign(message)
            .map_err(|_| Error::SigningFailed)?;
        signature.extend_from_slice(ed25519.as_ref());
        Ok(signature)
    }
}

impl fmt::Debug for HybridSigningKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HybridSigningKey")
            .field("key_id", &self.key_id())
            .finish_non_exhaustive()
    }
}
