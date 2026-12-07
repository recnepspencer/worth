use worth_store_physical_format::DurablePhysicalRootManifest;

/// A root generation whose data pages, manifest blocks and root selector are
/// all synchronized on media. Extent-copy sources and WAL truncation require
/// one; a [`super::CommittedRoot`] can never stand in for it.
///
/// Only the root owner mints one: from the root open read back from media,
/// or from a [`super::SuccessorRootTransition`] whose namespace
/// synchronization evidence names the successor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MaterializedRoot {
    manifest: DurablePhysicalRootManifest,
}

impl MaterializedRoot {
    /// The root open selected from media, before any commit runs.
    pub(in crate::physical_runtime::durability) fn reopened_from_media(
        manifest: DurablePhysicalRootManifest,
    ) -> Self {
        Self { manifest }
    }

    /// A successor whose namespace synchronization has completed. Only
    /// [`super::SuccessorRootTransition::materialize`] calls it.
    pub(super) fn synchronized_successor(manifest: DurablePhysicalRootManifest) -> Self {
        Self { manifest }
    }

    pub const fn generation(&self) -> u64 {
        self.manifest.generation()
    }

    pub const fn tree_identity(&self) -> u64 {
        self.manifest.tree_identity()
    }

    pub(in crate::physical_runtime) const fn manifest(&self) -> &DurablePhysicalRootManifest {
        &self.manifest
    }
}
