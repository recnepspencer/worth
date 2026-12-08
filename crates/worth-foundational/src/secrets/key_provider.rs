use std::fmt;
use zeroize::{ZeroizeOnDrop, Zeroizing};

use super::{KeyVersion, KmsScopeName};

/// A data encryption key with process-local memory custody.
pub struct ZeroizingDek(Zeroizing<[u8; 32]>);

impl ZeroizingDek {
    pub fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(Zeroizing::new(bytes))
    }

    pub fn expose(&self) -> &[u8; 32] {
        &self.0
    }

    pub(super) fn generate() -> Result<Self, KmsError> {
        let mut key = Zeroizing::new([0; 32]);
        getrandom::fill(key.as_mut()).map_err(|_| KmsError::Unavailable)?;
        Ok(Self(key))
    }
}

impl ZeroizeOnDrop for ZeroizingDek {}

impl fmt::Debug for ZeroizingDek {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        output.write_str("ZeroizingDek([redacted])")
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum KmsError {
    Unavailable,
    ScopeDenied,
    KeyVersionRetired,
    InvalidWrappedKey,
}

impl fmt::Display for KmsError {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        output.write_str(match self {
            Self::Unavailable => "key provider unavailable",
            Self::ScopeDenied => "key scope denied",
            Self::KeyVersionRetired => "key version retired",
            Self::InvalidWrappedKey => "wrapped key authentication failed",
        })
    }
}

impl std::error::Error for KmsError {}

/// Synchronous Home key custody. Implementations own provider I/O and key
/// access policy. A wrap at an explicit version must either use it or refuse.
pub trait KeyManagementProvider: Send + Sync + 'static {
    fn active_key_version(&self, scope: &KmsScopeName) -> Result<KeyVersion, KmsError>;
    fn wrap_dek(
        &self,
        scope: &KmsScopeName,
        version: KeyVersion,
        dek: &ZeroizingDek,
    ) -> Result<Vec<u8>, KmsError>;
    fn unwrap_dek(
        &self,
        scope: &KmsScopeName,
        version: KeyVersion,
        wrapped_dek: &[u8],
    ) -> Result<ZeroizingDek, KmsError>;
}
