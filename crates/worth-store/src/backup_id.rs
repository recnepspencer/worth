use worth_id::{Derivation, Domain};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BackupId {
    pub(crate) attempt: [u8; 32],
    pub(crate) digest: [u8; 32],
}

impl BackupId {
    pub(crate) fn bind(attempt: [u8; 32], header: &[u8]) -> Self {
        let digest = Derivation::new(Domain::RecoveryBase)
            .fixed(&attempt)
            .fixed(header)
            .finish();
        Self { attempt, digest }
    }

    pub fn from_bytes(bytes: [u8; 64]) -> Self {
        let (attempt, digest) = bytes.split_at(32);
        let mut id = Self {
            attempt: [0; 32],
            digest: [0; 32],
        };
        id.attempt.copy_from_slice(attempt);
        id.digest.copy_from_slice(digest);
        id
    }

    pub fn to_bytes(self) -> [u8; 64] {
        let mut bytes = [0; 64];
        let (attempt, digest) = bytes.split_at_mut(32);
        attempt.copy_from_slice(&self.attempt);
        digest.copy_from_slice(&self.digest);
        bytes
    }
}
