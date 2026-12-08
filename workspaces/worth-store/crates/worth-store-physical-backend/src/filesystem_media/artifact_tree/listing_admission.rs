use super::{ArtifactTreeDirectoryEntry, ArtifactTreeStorageAllocator};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArtifactTreeListingAllocationBoundary {
    ProviderIterator,
    EntryName,
    EntryRoster,
}

/// Mechanical live-storage changes; these confer no filesystem authority.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArtifactTreeListingStorageChange {
    Admit {
        boundary: ArtifactTreeListingAllocationBoundary,
        required_bytes: u64,
    },
    Settle {
        retained_bytes: u64,
    },
}

pub trait ArtifactTreeListingAllocator: ArtifactTreeStorageAllocator {
    fn listing_storage_change(
        &mut self,
        change: ArtifactTreeListingStorageChange,
    ) -> Result<(), Self::Denial>;

    fn allocate_listing_roster(
        &mut self,
        count: usize,
    ) -> Result<Vec<ArtifactTreeDirectoryEntry>, Self::Denial>;
}
