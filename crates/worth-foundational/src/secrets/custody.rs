use std::fmt;

use chacha20poly1305::{aead::AeadInPlace, KeyInit, Tag, XChaCha20Poly1305};
use serde::de::DeserializeOwned;
use zeroize::{Zeroize, Zeroizing};

use crate::facade::InlineBytes;

use super::secret_value::random_salt;
use super::{
    KeyManagementProvider, KeyVersion, KmsError, RevealedSecret, SecretDigest, SecretEnvelopeV1,
    SecretFieldBinding, SecretFieldSummary, SecretPlaintext, ZeroizingDek,
};

#[cfg(test)]
mod tests;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SecretCustodyDenial {
    KmsUnavailable(KmsError),
    SecretEnvelopeTampered,
    InvalidSecretValue,
    Capacity,
}

impl fmt::Display for SecretCustodyDenial {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        output.write_str(match self {
            Self::KmsUnavailable(_) => "secret key custody unavailable",
            Self::SecretEnvelopeTampered => "secret envelope authentication failed",
            Self::InvalidSecretValue => "secret value does not match its declared type",
            Self::Capacity => "secret envelope exceeds available storage",
        })
    }
}

impl std::error::Error for SecretCustodyDenial {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::KmsUnavailable(cause) => Some(cause),
            _ => None,
        }
    }
}

/// Seal one field only after its complete native identity is known.
pub fn seal_secret(
    provider: &dyn KeyManagementProvider,
    binding: SecretFieldBinding<'_>,
    plaintext: &SecretPlaintext,
) -> Result<InlineBytes, SecretCustodyDenial> {
    use SecretCustodyDenial::{Capacity, KmsUnavailable};
    let version = provider
        .active_key_version(binding.scope)
        .map_err(KmsUnavailable)?;
    let dek = ZeroizingDek::generate().map_err(KmsUnavailable)?;
    let salt = random_salt().map_err(KmsUnavailable)?;
    let digest = SecretDigest::commit(&salt, plaintext.bytes());
    let size = salt
        .len()
        .checked_add(plaintext.bytes().len())
        .ok_or(Capacity)?;
    let mut payload = Zeroizing::new(Vec::new());
    payload.try_reserve_exact(size).map_err(|_| Capacity)?;
    payload.extend_from_slice(salt.as_slice());
    payload.extend_from_slice(plaintext.bytes());
    encode_envelope(provider, binding, version, &dek, digest, &mut payload)
}

/// Opens an exact field with the key provider. Runtime callers establish the
/// entity and secret-read grants before entering this cryptographic boundary.
pub fn reveal_secret<T: DeserializeOwned + Zeroize>(
    provider: &dyn KeyManagementProvider,
    binding: SecretFieldBinding<'_>,
    bytes: &InlineBytes,
) -> Result<RevealedSecret<T>, SecretCustodyDenial> {
    let envelope = read_envelope(binding, bytes)?;
    let (_, payload) = open_envelope(provider, binding, &envelope)?;
    let (_, plaintext) = split_payload(&payload)?;
    serde_json::from_slice(plaintext)
        .map(RevealedSecret::new)
        .map_err(|_| SecretCustodyDenial::InvalidSecretValue)
}

/// Rewraps the key at a new version. The payload is resealed with a fresh
/// nonce because the wrapping version is part of its authenticated data.
pub fn rotate_secret(
    provider: &dyn KeyManagementProvider,
    binding: SecretFieldBinding<'_>,
    bytes: &InlineBytes,
    version: KeyVersion,
) -> Result<Option<InlineBytes>, SecretCustodyDenial> {
    let envelope = read_envelope(binding, bytes)?;
    let (dek, mut payload) = open_envelope(provider, binding, &envelope)?;
    if envelope.summary().key_version == version {
        return Ok(None);
    }
    encode_envelope(
        provider,
        binding,
        version,
        &dek,
        envelope.summary().digest,
        &mut payload,
    )
    .map(Some)
}

fn read_envelope<'a>(
    binding: SecretFieldBinding<'_>,
    bytes: &'a InlineBytes,
) -> Result<SecretEnvelopeV1<'a>, SecretCustodyDenial> {
    use SecretCustodyDenial::SecretEnvelopeTampered;
    let envelope = SecretEnvelopeV1::decode(bytes).map_err(|_| SecretEnvelopeTampered)?;
    if &envelope.summary().kms_scope != binding.scope {
        return Err(SecretEnvelopeTampered);
    }
    Ok(envelope)
}

fn open_envelope(
    provider: &dyn KeyManagementProvider,
    binding: SecretFieldBinding<'_>,
    envelope: &SecretEnvelopeV1<'_>,
) -> Result<(ZeroizingDek, Zeroizing<Vec<u8>>), SecretCustodyDenial> {
    use SecretCustodyDenial::{Capacity, KmsUnavailable, SecretEnvelopeTampered};
    let summary = envelope.summary();
    let dek = provider
        .unwrap_dek(binding.scope, summary.key_version, envelope.wrapped_dek())
        .map_err(|cause| match cause {
            KmsError::InvalidWrappedKey => SecretEnvelopeTampered,
            other => KmsUnavailable(other),
        })?;
    let (ciphertext, tag) = envelope
        .ciphertext()
        .split_last_chunk::<16>()
        .ok_or(SecretEnvelopeTampered)?;
    let mut payload = Zeroizing::new(Vec::new());
    payload
        .try_reserve_exact(ciphertext.len())
        .map_err(|_| Capacity)?;
    payload.extend_from_slice(ciphertext);
    XChaCha20Poly1305::new(dek.expose().into())
        .decrypt_in_place_detached(
            envelope.nonce().into(),
            &binding.associated_data(summary.key_version),
            payload.as_mut_slice(),
            Tag::from_slice(tag),
        )
        .map_err(|_| SecretEnvelopeTampered)?;
    let (salt, plaintext) = split_payload(&payload)?;
    if SecretDigest::commit(salt, plaintext) != summary.digest {
        return Err(SecretEnvelopeTampered);
    }
    Ok((dek, payload))
}

fn split_payload(payload: &[u8]) -> Result<(&[u8; 32], &[u8]), SecretCustodyDenial> {
    payload
        .split_first_chunk()
        .ok_or(SecretCustodyDenial::SecretEnvelopeTampered)
}

fn encode_envelope(
    provider: &dyn KeyManagementProvider,
    binding: SecretFieldBinding<'_>,
    version: KeyVersion,
    dek: &ZeroizingDek,
    digest: SecretDigest,
    payload: &mut [u8],
) -> Result<InlineBytes, SecretCustodyDenial> {
    use SecretCustodyDenial::{Capacity, KmsUnavailable};
    let wrapped = provider
        .wrap_dek(binding.scope, version, dek)
        .map_err(KmsUnavailable)?;
    let mut nonce = [0; 24];
    getrandom::fill(&mut nonce).map_err(|_| KmsUnavailable(KmsError::Unavailable))?;
    let tag = XChaCha20Poly1305::new(dek.expose().into())
        .encrypt_in_place_detached((&nonce).into(), &binding.associated_data(version), payload)
        .map_err(|_| Capacity)?;
    let mut ciphertext = Vec::new();
    ciphertext
        .try_reserve_exact(payload.len().checked_add(tag.len()).ok_or(Capacity)?)
        .map_err(|_| Capacity)?;
    ciphertext.extend_from_slice(payload);
    ciphertext.extend_from_slice(&tag);
    SecretEnvelopeV1::from_parts(
        SecretFieldSummary {
            digest,
            key_version: version,
            kms_scope: binding.scope.clone(),
        },
        &wrapped,
        nonce,
        &ciphertext,
    )
    .and_then(|envelope| envelope.encode())
    .map_err(|_| Capacity)
}
