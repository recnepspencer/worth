//! Exact identity of a derived Signal entry within an admitted branch basis.
use crate::data::handle::NodeId;
use worth_foundational_identities::facade::CanonicalDigestId;

/// Canonical digest of the input dependency snapshot in declaration order.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct InputDependencyDigest(CanonicalDigestId);

/// One member of the complete dependency snapshot, in canonical order.
pub enum OverlayInputDependency {
    Branched(CanonicalDigestId),
    Volatile,
}

impl InputDependencyDigest {
    /// A volatile dependency makes the entire result ineligible for persistence.
    pub fn from_inputs(inputs: &[OverlayInputDependency]) -> Option<Self> {
        let mut digest = worth_foundational::Sha256Digest::default();
        digest.update(b"worth:signal-overlay-inputs:v1");
        for input in inputs {
            let OverlayInputDependency::Branched(input) = input else {
                return None;
            };
            digest.update(input.bytes());
        }
        Some(Self(CanonicalDigestId::new(digest.finish())))
    }
}

/// Canonical digest of the complete admitted disclosure scope.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct DisclosureScopeKey(pub CanonicalDigestId);

/// Canonical identity of the installed schema and authored Signal program.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct SchemaVersionDigest(pub CanonicalDigestId);

impl SchemaVersionDigest {
    pub fn from_program(schema: CanonicalDigestId, revision: CanonicalDigestId) -> Self {
        let mut digest = worth_foundational::Sha256Digest::default();
        digest.update(b"worth:signal-overlay-program:v1");
        digest.update(schema.bytes());
        digest.update(revision.bytes());
        Self(CanonicalDigestId::new(digest.finish()))
    }
}

/// Every dimension belongs to the identity used by the persisted lookup.
///
/// ```compile_fail,E0027
/// use worth_signal::facade::durability::OverlayEntryKey;
///
/// fn ignore_disclosure_scope(key: OverlayEntryKey) {
///     let OverlayEntryKey {
///         node_id: _,
///         input_dependency_digest: _,
///         schema_version_digest: _,
///     } = key;
/// }
/// ```
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct OverlayEntryKey {
    pub node_id: NodeId,
    pub input_dependency_digest: InputDependencyDigest,
    pub disclosure_scope_key: DisclosureScopeKey,
    pub schema_version_digest: SchemaVersionDigest,
}

pub(super) const KEY_BYTES: usize = 104;
pub(super) const SCOPE_BYTES: std::ops::Range<usize> = 40..72;
pub(super) const SCHEMA_BYTES: std::ops::Range<usize> = 72..KEY_BYTES;

impl OverlayEntryKey {
    // Keep this destructure exhaustive. Extending the key must break the
    // encoder until the new dimension is included in the wire identity.
    #[deny(unused_variables)]
    pub(super) fn encode(self) -> [u8; KEY_BYTES] {
        let Self {
            node_id,
            input_dependency_digest: InputDependencyDigest(input_dependency_digest),
            disclosure_scope_key: DisclosureScopeKey(disclosure_scope_key),
            schema_version_digest: SchemaVersionDigest(schema_version_digest),
        } = self;
        let mut bytes = [0; KEY_BYTES];
        bytes[..4].copy_from_slice(&node_id.index().to_be_bytes());
        bytes[4..8].copy_from_slice(&node_id.generation().to_be_bytes());
        bytes[8..40].copy_from_slice(input_dependency_digest.bytes());
        bytes[SCOPE_BYTES].copy_from_slice(disclosure_scope_key.bytes());
        bytes[SCHEMA_BYTES].copy_from_slice(schema_version_digest.bytes());
        bytes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wire_identity_changes_with_either_disclosure_scope_or_schema_version() {
        let key = OverlayEntryKey {
            node_id: NodeId::new(1, 2),
            input_dependency_digest: InputDependencyDigest(CanonicalDigestId::new([3; 32])),
            disclosure_scope_key: DisclosureScopeKey(CanonicalDigestId::new([4; 32])),
            schema_version_digest: SchemaVersionDigest(CanonicalDigestId::new([5; 32])),
        };
        let other_scope = OverlayEntryKey {
            disclosure_scope_key: DisclosureScopeKey(CanonicalDigestId::new([6; 32])),
            ..key
        };
        let other_schema = OverlayEntryKey {
            schema_version_digest: SchemaVersionDigest(CanonicalDigestId::new([7; 32])),
            ..key
        };
        assert_ne!(key.encode(), other_scope.encode());
        assert_ne!(key.encode(), other_schema.encode());
    }
}
