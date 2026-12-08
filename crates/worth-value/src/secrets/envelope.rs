//! Sealed secret values and the summary an ordinary read may disclose.

use std::fmt;
use std::marker::PhantomData;

use sha2::{Digest as _, Sha256};

use super::{KeyVersion, KmsScope};
use crate::codec::{ColumnReader, ColumnWriter, TypeFingerprint, WorthBinaryValue};
use crate::{Error, InlineBytes};

const SALT_BYTES: usize = 32;
const TAG_BYTES: usize = 16;

/// A salted commitment to a plaintext. The salt is sealed with the secret and
/// survives key rotation, so the commitment does too.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct SecretDigest([u8; 32]);

impl SecretDigest {
    pub(crate) fn commit(salt: &[u8; SALT_BYTES], plaintext: &[u8]) -> Self {
        let mut hash = Sha256::new();
        hash.update(b"worth.secret.digest.v1");
        hash.update(salt);
        hash.update(plaintext);
        Self(hash.finalize().into())
    }

    pub const fn to_bytes(self) -> [u8; 32] {
        self.0
    }
}

/// What an ordinary read of a secret field observes: never the plaintext.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SecretSummary {
    digest: SecretDigest,
    version: KeyVersion,
    scope: KmsScope,
}

impl SecretSummary {
    pub fn digest(&self) -> SecretDigest {
        self.digest
    }

    pub fn key_version(&self) -> KeyVersion {
        self.version
    }

    pub fn scope(&self) -> &KmsScope {
        &self.scope
    }
}

/// A sealed secret column value: the wrapped data key, nonce and
/// authenticated ciphertext of `salt ‖ plaintext`, plus its public summary.
#[derive(Clone, Eq, PartialEq)]
pub struct SecretEnvelope {
    summary: SecretSummary,
    wrapped_key: InlineBytes,
    nonce: [u8; 24],
    ciphertext: InlineBytes,
}

impl SecretEnvelope {
    pub(crate) fn new(
        summary: SecretSummary,
        wrapped_key: Vec<u8>,
        nonce: [u8; 24],
        ciphertext: Vec<u8>,
    ) -> Result<Self, Error> {
        if wrapped_key.is_empty() || ciphertext.len() < SALT_BYTES + TAG_BYTES {
            return Err(Error::SecretTampered);
        }
        Ok(Self {
            summary,
            wrapped_key: InlineBytes::try_new(wrapped_key)?,
            nonce,
            ciphertext: InlineBytes::try_new(ciphertext)?,
        })
    }

    pub(crate) fn summary_parts(
        digest: SecretDigest,
        version: KeyVersion,
        scope: KmsScope,
    ) -> SecretSummary {
        SecretSummary {
            digest,
            version,
            scope,
        }
    }

    pub fn summary(&self) -> &SecretSummary {
        &self.summary
    }

    pub(crate) fn wrapped_key(&self) -> &[u8] {
        self.wrapped_key.as_bytes()
    }

    pub(crate) fn nonce(&self) -> &[u8; 24] {
        &self.nonce
    }

    pub(crate) fn ciphertext(&self) -> &[u8] {
        self.ciphertext.as_bytes()
    }
}

impl fmt::Debug for SecretEnvelope {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SecretEnvelope")
            .field("summary", &self.summary)
            .finish_non_exhaustive()
    }
}

impl WorthBinaryValue for SecretEnvelope {
    const FINGERPRINT: TypeFingerprint = TypeFingerprint::new("worth.secret_envelope", 1)
        .field("digest", <[u8; 32]>::FINGERPRINT)
        .field("version", u32::FINGERPRINT)
        .field("scope", String::FINGERPRINT)
        .field("wrapped_key", InlineBytes::FINGERPRINT)
        .field("nonce", <[u8; 24]>::FINGERPRINT)
        .field("ciphertext", InlineBytes::FINGERPRINT);
    const MIN_WIRE_BYTES: usize = 32 + 4 + 4 + 4 + 24 + 4;

    fn encode(&self, out: &mut ColumnWriter) -> Result<(), Error> {
        out.write(&self.summary.digest.0)?;
        out.write(&self.summary.version.get())?;
        out.write(&self.summary.scope.as_str().to_owned())?;
        out.write(&self.wrapped_key)?;
        out.write(&self.nonce)?;
        out.write(&self.ciphertext)
    }

    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, Error> {
        let digest = SecretDigest(input.read()?);
        let version = KeyVersion::new(input.read()?);
        let scope = KmsScope::new(input.read::<String>()?)?;
        let wrapped_key: InlineBytes = input.read()?;
        let nonce = input.read()?;
        let ciphertext: InlineBytes = input.read()?;
        Self::new(
            Self::summary_parts(digest, version, scope),
            wrapped_key.into_vec(),
            nonce,
            ciphertext.into_vec(),
        )
    }
}

/// The ordinary read projection of a secret field whose plaintext type is
/// `T`: it carries the summary and nothing that can be opened.
pub struct SecretField<T> {
    summary: SecretSummary,
    revealed: PhantomData<fn() -> T>,
}

impl<T> SecretField<T> {
    pub fn from_envelope(envelope: &SecretEnvelope) -> Self {
        Self {
            summary: envelope.summary.clone(),
            revealed: PhantomData,
        }
    }

    pub fn summary(&self) -> &SecretSummary {
        &self.summary
    }
}

impl<T> Clone for SecretField<T> {
    fn clone(&self) -> Self {
        Self {
            summary: self.summary.clone(),
            revealed: PhantomData,
        }
    }
}

impl<T> fmt::Debug for SecretField<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.summary.fmt(f)
    }
}
