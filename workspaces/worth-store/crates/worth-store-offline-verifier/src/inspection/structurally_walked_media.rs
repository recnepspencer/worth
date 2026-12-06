use std::path::Path;

use crate::OfflinePhysicalArtifactFamily;
use worth_store_physical_backend::{OfflineMediaConsistencyBasis, OfflineMediaFileIdentity};
use worth_store_physical_format::PhysicalGenerationOwner;

use super::OfflineInspectionCounters;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OfflineStructuralIdentification {
    /// The family is only a routing hint derived from the path. No owner
    /// decoder has admitted the artifact's structure or generation.
    FileNameHint,
    /// A physical-format owner decoded the artifact and bound its coordinates.
    OwnerDecoded,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OfflineWalkedFile {
    source_index: usize,
    source: OfflineMediaFileIdentity,
    family: OfflinePhysicalArtifactFamily,
    content_digest: [u8; 32],
    structural_identification: OfflineStructuralIdentification,
    generation: Option<u64>,
    physical_owner: Option<PhysicalGenerationOwner>,
}

impl OfflineWalkedFile {
    pub(crate) fn new(
        source_index: usize,
        source: OfflineMediaFileIdentity,
        family: OfflinePhysicalArtifactFamily,
        content_digest: [u8; 32],
    ) -> Self {
        Self {
            source_index,
            source,
            family,
            content_digest,
            structural_identification: OfflineStructuralIdentification::FileNameHint,
            generation: None,
            physical_owner: None,
        }
    }
    pub const fn source_index(&self) -> usize {
        self.source_index
    }
    pub fn path(&self) -> &Path {
        self.source.path()
    }
    pub const fn length(&self) -> u64 {
        self.source.length()
    }
    pub const fn family(&self) -> OfflinePhysicalArtifactFamily {
        self.family
    }
    pub const fn content_digest(&self) -> [u8; 32] {
        self.content_digest
    }
    pub const fn source(&self) -> &OfflineMediaFileIdentity {
        &self.source
    }
    pub const fn structural_identification(&self) -> OfflineStructuralIdentification {
        self.structural_identification
    }
    pub const fn generation(&self) -> Option<u64> {
        self.generation
    }
    pub const fn physical_owner(&self) -> Option<PhysicalGenerationOwner> {
        self.physical_owner
    }
}

#[derive(Debug)]
pub struct StructurallyWalkedMedia {
    consistency_basis: OfflineMediaConsistencyBasis,
    files: Vec<OfflineWalkedFile>,
    counters: OfflineInspectionCounters,
}

impl StructurallyWalkedMedia {
    pub(crate) fn new(
        consistency_basis: OfflineMediaConsistencyBasis,
        files: Vec<OfflineWalkedFile>,
        counters: OfflineInspectionCounters,
    ) -> Self {
        Self {
            consistency_basis,
            files,
            counters,
        }
    }
    pub const fn consistency_basis(&self) -> &OfflineMediaConsistencyBasis {
        &self.consistency_basis
    }
    pub fn files(&self) -> &[OfflineWalkedFile] {
        &self.files
    }
    pub const fn counters(&self) -> OfflineInspectionCounters {
        self.counters
    }
    pub fn admitted_bytes(&self) -> u64 {
        self.counters.bytes_read()
    }

    pub fn owned_allocation_bytes(&self) -> Option<u64> {
        let basis = self.consistency_basis.owned_allocation_bytes()?;
        let rows = u64::try_from(self.files.capacity())
            .ok()?
            .checked_mul(std::mem::size_of::<OfflineWalkedFile>() as u64)?;
        self.files
            .iter()
            .try_fold(basis.checked_add(rows)?, |total, file| {
                total.checked_add(file.source.owned_allocation_bytes()?)
            })
    }
}
