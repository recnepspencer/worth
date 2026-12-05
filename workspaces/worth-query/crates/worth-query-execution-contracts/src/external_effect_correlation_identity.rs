use worth_foundational_identities::facade::CanonicalDigestId;

/// Query-owned correlation identity. Equality is digest equality only.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct ExternalEffectCorrelationIdentity {
    digest: CanonicalDigestId,
}

impl ExternalEffectCorrelationIdentity {
    pub const fn from_digest(digest: CanonicalDigestId) -> Self {
        Self { digest }
    }

    pub const fn digest(&self) -> &CanonicalDigestId {
        &self.digest
    }

    pub fn bytes(&self) -> &[u8; 32] {
        self.digest.bytes()
    }
}
