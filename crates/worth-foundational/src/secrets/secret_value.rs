use std::{fmt, io, marker::PhantomData, sync::Arc};

use serde::{ser::SerializeStruct, Serialize, Serializer};
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

use super::{KmsError, SecretDigest};
use crate::facade::InlineBytes;

/// A secret payload that can be decoded under custody and wiped on drop.
pub trait SecretValue: serde::de::DeserializeOwned + Zeroize {}
impl<T: serde::de::DeserializeOwned + Zeroize> SecretValue for T {}

/// An action input that serializes as an opaque commitment and byte length.
pub struct SecretInput<T> {
    plaintext: SecretPlaintext,
    digest: SecretDigest,
    value: PhantomData<fn() -> T>,
}

/// Encoded, process-local plaintext lent to the field's pre-publication owner.
/// Each holder keeps the buffer alive until its last loan drops.
#[derive(Clone)]
pub struct SecretPlaintext(Arc<Zeroizing<Vec<u8>>>);

impl SecretPlaintext {
    pub(super) fn bytes(&self) -> &[u8] {
        &self.0
    }

    pub fn retained_bytes(&self) -> usize {
        self.0.capacity()
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SecretInputDenial {
    Encoding,
    Randomness,
}

impl fmt::Display for SecretInputDenial {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        output.write_str(match self {
            Self::Encoding => "secret input could not be encoded",
            Self::Randomness => "secret input commitment could not be generated",
        })
    }
}

impl std::error::Error for SecretInputDenial {}

impl<T: Serialize + Zeroize> SecretInput<T> {
    pub fn new(value: T) -> Result<Self, SecretInputDenial> {
        let value = Zeroizing::new(value);
        let mut buffer = PlaintextWriter(Zeroizing::new(Vec::new()));
        serde_json::to_writer(&mut buffer, &*value).map_err(|_| SecretInputDenial::Encoding)?;
        // The audit marker stays stable when the same input is retried.
        let salt = random_salt().map_err(|_| SecretInputDenial::Randomness)?;
        let digest = SecretDigest::commit(&salt, &buffer.0);
        Ok(Self {
            plaintext: SecretPlaintext(Arc::new(buffer.0)),
            digest,
            value: PhantomData,
        })
    }
}

impl<T> SecretInput<T> {
    #[doc(hidden)]
    pub fn lend_to_sealer(&self) -> SecretPlaintext {
        self.plaintext.clone()
    }
}

impl<T> Clone for SecretInput<T> {
    fn clone(&self) -> Self {
        Self {
            plaintext: self.plaintext.clone(),
            digest: self.digest,
            value: PhantomData,
        }
    }
}

impl<T> ZeroizeOnDrop for SecretInput<T> {}

impl<T> Serialize for SecretInput<T> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut redacted = serializer.serialize_struct("SecretInput", 2)?;
        redacted.serialize_field("digest", &self.digest)?;
        redacted.serialize_field("byte_len", &self.plaintext.bytes().len())?;
        redacted.end()
    }
}

/// A reveal response owns its plaintext. It can be explicitly borrowed and is
/// excluded from ordinary serialization.
pub struct RevealedSecret<T: Zeroize>(Zeroizing<T>);

impl<T: Zeroize> RevealedSecret<T> {
    pub(super) fn new(value: T) -> Self {
        Self(Zeroizing::new(value))
    }

    pub fn expose(&self) -> &T {
        &self.0
    }
}

impl<T: Zeroize> ZeroizeOnDrop for RevealedSecret<T> {}

impl<T> fmt::Debug for SecretInput<T> {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, output)
    }
}

impl<T> fmt::Display for SecretInput<T> {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        output.write_str("SecretInput([redacted])")
    }
}

impl fmt::Debug for SecretPlaintext {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        output.write_str("SecretPlaintext([redacted])")
    }
}

impl<T: Zeroize> fmt::Debug for RevealedSecret<T> {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, output)
    }
}

impl<T: Zeroize> fmt::Display for RevealedSecret<T> {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        output.write_str("RevealedSecret([redacted])")
    }
}

pub(super) fn random_salt() -> Result<Zeroizing<[u8; 32]>, KmsError> {
    let mut salt = Zeroizing::new([0; 32]);
    getrandom::fill(salt.as_mut()).map_err(|_| KmsError::Unavailable)?;
    Ok(salt)
}

struct PlaintextWriter(Zeroizing<Vec<u8>>);

impl io::Write for PlaintextWriter {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        let length = self
            .0
            .len()
            .checked_add(data.len())
            .ok_or(io::ErrorKind::FileTooLarge)?;
        InlineBytes::admit_length(length).map_err(|_| io::ErrorKind::FileTooLarge)?;
        if length > self.0.capacity() {
            // Vec growth could release the previous allocation without wiping it.
            let capacity = length
                .max(self.0.capacity().saturating_mul(2))
                .min(InlineBytes::MAXIMUM_LENGTH);
            let mut replacement = Zeroizing::new(Vec::new());
            replacement
                .try_reserve_exact(capacity)
                .map_err(|_| io::ErrorKind::OutOfMemory)?;
            replacement.extend_from_slice(&self.0);
            self.0 = replacement;
        }
        self.0.extend_from_slice(data);
        Ok(data.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
