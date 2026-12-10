//! The key custody seam.

use std::fmt;

use zeroize::{ZeroizeOnDrop, Zeroizing};

use super::CipherSuite;
use crate::Error;

/// A logical key scope a provider resolves to its own keys: non-empty, with
/// neither whitespace nor NUL.
#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct KmsScope(String);

impl KmsScope {
    pub fn new(name: impl Into<String>) -> Result<Self, Error> {
        let name = name.into();
        if name.is_empty() || name.contains(char::is_whitespace) || name.contains('\0') {
            return Err(Error::InvalidText {
                what: "key scope (non-empty, no whitespace or NUL)",
            });
        }
        Ok(Self(name))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// A provider key revision within one scope.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct KeyVersion(u32);

impl KeyVersion {
    pub const fn new(version: u32) -> Self {
        Self(version)
    }

    pub const fn get(self) -> u32 {
        self.0
    }
}

/// A 256-bit data key, wiped from memory when dropped.
pub struct DataKey(Zeroizing<[u8; 32]>);

impl DataKey {
    pub fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(Zeroizing::new(bytes))
    }

    pub fn expose(&self) -> &[u8; 32] {
        &self.0
    }
}

impl ZeroizeOnDrop for DataKey {}

impl fmt::Debug for DataKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("DataKey([redacted])")
    }
}

/// Home key custody: wraps and unwraps data keys, and is the only source of
/// randomness secret sealing uses, so a deterministic provider makes sealing
/// reproducible under test and replay.
///
/// A wrap at an explicit version uses that version or refuses.
pub trait KeyProvider: Send + Sync {
    fn active_version(&self, scope: &KmsScope) -> Result<KeyVersion, Error>;

    /// The cipher new payloads in `scope` are sealed with.
    fn payload_suite(&self, scope: &KmsScope) -> Result<CipherSuite, Error>;

    fn wrap_key(
        &self,
        scope: &KmsScope,
        version: KeyVersion,
        key: &DataKey,
    ) -> Result<Vec<u8>, Error>;

    fn unwrap_key(
        &self,
        scope: &KmsScope,
        version: KeyVersion,
        wrapped: &[u8],
    ) -> Result<DataKey, Error>;

    /// Fills `out` with cryptographically secure random bytes.
    fn fill_random(&self, out: &mut [u8]) -> Result<(), Error>;
}
