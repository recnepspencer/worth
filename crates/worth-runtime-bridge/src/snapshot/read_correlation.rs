use std::sync::Arc;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SnapshotReadCorrelationId {
    value: Arc<str>,
}

impl SnapshotReadCorrelationId {
    pub(super) fn from_native_request_basis(canonical_basis: &str) -> Self {
        let digest = crate::canonical_digest::canonical_digest(canonical_basis);
        Self {
            value: Arc::from(digest.for_domain("snapshot-read-correlation")),
        }
    }

    pub fn as_str(&self) -> &str {
        self.value.as_ref()
    }
}
