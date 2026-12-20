//! Sealed secret values and the summary an ordinary read may disclose.

use std::fmt;
use std::marker::PhantomData;

use worth_id::{Derivation, Domain};

use super::cipher_suite::TAG_BYTES;
use super::{CipherSuite, KeyVersion, KmsScope};
use crate::codec::{ColumnReader, ColumnWriter, TypeFingerprint, WorthBinaryValue};
use crate::{Error, InlineBytes};

const SALT_BYTES: usize = 32;

/// A salted commitment to a plaintext. The salt is sealed with the secret and
/// survives key rotation, so the commitment does too.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct SecretDigest([u8; 32]);

impl SecretDigest {
    pub(super) fn commit(salt: &[u8; SALT_BYTES], plaintext: &[u8]) -> Self {
        let commitment = Derivation::new(Domain::SecretDigest)
            .fixed(salt)
            .framed(plaintext);
        Self(commitment.finish())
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

/// A sealed secret column value: the cipher suite, wrapped data key, nonce
/// and authenticated ciphertext of `salt ‖ plaintext`, plus its public
/// summary.
#[derive(Clone, Eq, PartialEq)]
pub struct SecretEnvelope {
    summary: SecretSummary,
    suite: CipherSuite,
    wrapped_key: InlineBytes,
    nonce: InlineBytes,
    ciphertext: InlineBytes,
}

/// An envelope's sealed parts, framing not yet checked.
pub(crate) struct Sealed {
    pub(crate) suite: CipherSuite,
    pub(crate) wrapped_key: InlineBytes,
    pub(crate) nonce: InlineBytes,
    pub(crate) ciphertext: InlineBytes,
}

impl SecretEnvelope {
    /// An independent copy of the sealed buffers, without opening the secret.
    pub fn detached(&self) -> Self {
        Self {
            summary: self.summary.clone(),
            suite: self.suite,
            wrapped_key: self.wrapped_key.detached(),
            nonce: self.nonce.detached(),
            ciphertext: self.ciphertext.detached(),
        }
    }

    /// Admits `sealed` only when its nonce is its suite's width and its
    /// ciphertext holds at least the salt and tag.
    pub(crate) fn new(summary: SecretSummary, sealed: Sealed) -> Result<Self, Error> {
        if sealed.wrapped_key.is_empty()
            || sealed.nonce.len() != sealed.suite.nonce_len()
            || sealed.ciphertext.len() < SALT_BYTES + TAG_BYTES
        {
            return Err(Error::SecretTampered);
        }
        Ok(Self {
            summary,
            suite: sealed.suite,
            wrapped_key: sealed.wrapped_key,
            nonce: sealed.nonce,
            ciphertext: sealed.ciphertext,
        })
    }

    pub(super) fn summary_parts(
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

    /// The cipher the payload is sealed with.
    pub fn suite(&self) -> CipherSuite {
        self.suite
    }

    pub(super) fn wrapped_key(&self) -> &[u8] {
        self.wrapped_key.as_bytes()
    }

    pub(crate) fn nonce(&self) -> &[u8] {
        self.nonce.as_bytes()
    }

    pub(crate) fn ciphertext(&self) -> &[u8] {
        self.ciphertext.as_bytes()
    }
}

impl fmt::Debug for SecretEnvelope {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SecretEnvelope")
            .field("summary", &self.summary)
            .field("suite", &self.suite)
            .finish_non_exhaustive()
    }
}

impl WorthBinaryValue for SecretEnvelope {
    const FINGERPRINT: TypeFingerprint = TypeFingerprint::__derived_new("worth.secret_envelope", 2)
        .__derived_field("digest", <[u8; 32]>::FINGERPRINT)
        .__derived_field("version", u32::FINGERPRINT)
        .__derived_field("scope", String::FINGERPRINT)
        .__derived_field("suite", u8::FINGERPRINT)
        .__derived_field("wrapped_key", InlineBytes::FINGERPRINT)
        .__derived_field("nonce", InlineBytes::FINGERPRINT)
        .__derived_field("ciphertext", InlineBytes::FINGERPRINT);
    const MIN_WIRE_BYTES: usize = 32 + 4 + 4 + 1 + 4 + 4 + 4;

    fn encode(&self, out: &mut ColumnWriter) -> Result<(), Error> {
        out.write(&self.summary.digest.0)?;
        out.write(&self.summary.version.get())?;
        out.write(&self.summary.scope.as_str().to_owned())?;
        out.write(&self.suite.tag())?;
        out.write(&self.wrapped_key)?;
        out.write(&self.nonce)?;
        out.write(&self.ciphertext)
    }

    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, Error> {
        let digest = SecretDigest(input.read()?);
        let version = KeyVersion::new(input.read()?);
        let scope = KmsScope::new(input.read::<String>()?)?;
        let suite = CipherSuite::from_tag(input.read()?)?;
        let sealed = Sealed {
            suite,
            wrapped_key: input.read()?,
            nonce: input.read()?,
            ciphertext: input.read()?,
        };
        Self::new(Self::summary_parts(digest, version, scope), sealed)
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
