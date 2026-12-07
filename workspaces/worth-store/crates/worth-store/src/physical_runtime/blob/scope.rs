use worth_store_physical_format::{
    AdmittedStoreCustodyScope, StoreCurrentAuthorityWitness, StoreCustodyScope,
    StoreCustodyScopeIdentity,
};

/// Store-admitted blob custody scope. Only a current Store authority can mint
/// this value; neither a raw fingerprint nor an identity-provider claim can.
///
/// Every blob declaration, publication and reuse claim persists this scope's
/// fingerprint, and reads, resumes and reclaims compare it before touching a
/// chunk, so a scope admitted at another physical boundary sees none of them.
#[derive(Debug, PartialEq, Eq)]
pub struct AdmittedBlobScope {
    identity: StoreCustodyScopeIdentity,
}

impl AdmittedBlobScope {
    pub fn admit(current: &StoreCurrentAuthorityWitness) -> Self {
        Self {
            identity: AdmittedStoreCustodyScope::admit(current, StoreCustodyScope::BlobChunks)
                .identity(),
        }
    }

    pub(super) fn fingerprint(&self) -> [u8; 32] {
        self.identity.stable_fingerprint()
    }
}
