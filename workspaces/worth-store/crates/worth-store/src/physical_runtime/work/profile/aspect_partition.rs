//! The one partition an aspect binding or a work scope covers.

/// A whole named partition. Bindings and work scopes over the same name
/// cover the same partition.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PhysicalAspectPartition(Box<str>);

impl PhysicalAspectPartition {
    /// Covers the whole partition `name`, which must be nonempty.
    pub fn whole_partition(name: impl Into<String>) -> Self {
        let name = name.into();
        assert!(!name.is_empty(), "a partition is named");
        Self(name.into_boxed_str())
    }

    pub fn name(&self) -> &str {
        &self.0
    }

    /// Feeds the partition into an identity digest in its stable framing:
    /// one segment, its length and bytes, then whole-subtree coverage.
    pub(super) fn update_digest(&self, digest: &mut sha2::Sha256) {
        use sha2::Digest;
        digest.update([1]);
        digest.update(1_u64.to_le_bytes());
        digest.update((self.0.len() as u64).to_le_bytes());
        digest.update(self.0.as_bytes());
        digest.update([2]);
    }
}
