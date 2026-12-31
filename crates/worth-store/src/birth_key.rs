//! Writer-only key material. Only the manifest and private backup object
//! codecs can see its bytes. Keeping one allocation also covers clones.
use std::sync::Arc;
use zeroize::Zeroizing;

#[derive(Clone, Eq, PartialEq)]
pub struct BirthKey(Arc<Zeroizing<[u8; 32]>>);

impl std::fmt::Debug for BirthKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("BirthKey(..)")
    }
}

impl BirthKey {
    pub fn new(bytes: [u8; 32]) -> Option<Self> {
        let key = Zeroizing::new(bytes);
        crate::kernel::nonzero_birth_key(key.as_ref()).then(|| Self(Arc::new(key)))
    }

    pub(crate) fn bytes(&self) -> &[u8; 32] {
        &self.0
    }

    pub(crate) fn commitment(&self, attempt: [u8; 32]) -> [u8; 32] {
        worth_id::derive(
            worth_id::Domain::RecoveryPart,
            &[b"birth-key", &attempt, self.bytes()],
        )
    }

    /// The key is dedicated to this fixed-width, domain-separated input.
    pub fn run_seed(&self, partition: [u8; 32], number: u64) -> [u8; 32] {
        let mut mac = blake3::Hasher::new_keyed(self.bytes());
        mac.update(b"worth.birth.v1")
            .update(&partition)
            .update(&number.to_le_bytes());
        *mac.finalize().as_bytes()
    }
}
