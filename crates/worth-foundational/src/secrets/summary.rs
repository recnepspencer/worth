use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

use super::{KeyVersion, KmsScopeName};

/// A commitment computed with a fresh, confidential salt for each secret.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(transparent)]
pub struct SecretDigest([u8; 32]);

impl SecretDigest {
    pub fn commit(salt: &[u8; 32], plaintext: &[u8]) -> Self {
        let mut hash = Sha256::new();
        hash.update(b"worth.secret.digest.v1");
        hash.update(salt);
        hash.update(plaintext);
        Self(hash.finalize().into())
    }

    pub const fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    pub const fn bytes(self) -> [u8; 32] {
        self.0
    }
}

/// Metadata an ordinary field read can disclose without consulting a provider.
#[derive(Clone, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
pub struct SecretFieldSummary {
    pub digest: SecretDigest,
    pub key_version: KeyVersion,
    pub kms_scope: KmsScopeName,
}
