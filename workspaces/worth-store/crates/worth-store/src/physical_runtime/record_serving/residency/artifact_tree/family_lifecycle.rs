use worth_store_physical_backend::{ArtifactTreeDirectory, ArtifactTreeFailure};
use worth_store_physical_format::RecordArtifactFile;

use super::{PhysicalRecordArtifactTree, RecordFamilyCreationFailure, RecordFamilyInventory};

impl PhysicalRecordArtifactTree<'_> {
    pub(in crate::physical_runtime::record_serving) fn inventory(
        &self,
    ) -> Result<RecordFamilyInventory, ArtifactTreeFailure> {
        let family = self
            .tree
            .directory_exists(&self.directories.record_family)?;
        let staging = self
            .tree
            .directory_exists(&self.directories.record_staging)?;
        if !family && !staging {
            let other_store_artifacts = self
                .tree
                .directory_has_entries(&self.directories.families)?
                || self.tree.directory_has_entries(&self.directories.staging)?;
            return Ok(if other_store_artifacts {
                RecordFamilyInventory::Residue
            } else {
                RecordFamilyInventory::ProvenAbsent
            });
        }
        let catalog = self
            .tree
            .file_exists(&self.artifact(RecordArtifactFile::BootstrapCatalog))?;
        if family && staging && self.all_family_directories_exist()? && catalog {
            Ok(RecordFamilyInventory::Published)
        } else {
            Ok(RecordFamilyInventory::Residue)
        }
    }

    pub(in crate::physical_runtime::record_serving) fn create_record_family(
        &self,
    ) -> Result<(), RecordFamilyCreationFailure> {
        self.tree
            .create_directory(&self.directories.record_family)
            .map_err(RecordFamilyCreationFailure::BeforeEffect)?;
        self.synchronize_created_directory_parent(&self.directories.families)?;
        self.create_and_publish_directory(
            &self.directories.record_staging,
            &self.directories.staging,
        )?;
        for directory in self.family_directories() {
            self.tree
                .create_directory(directory)
                .map_err(RecordFamilyCreationFailure::AfterEffect)?;
        }
        self.synchronize_created_directory_parent(&self.directories.record_family)
    }

    fn all_family_directories_exist(&self) -> Result<bool, ArtifactTreeFailure> {
        for directory in self.family_directories() {
            if !self.tree.directory_exists(directory)? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn family_directories(&self) -> [&ArtifactTreeDirectory; 5] {
        [
            &self.directories.root_manifests,
            &self.directories.page_segments,
            &self.directories.segment_manifests,
            &self.directories.arenas,
            &self.directories.free_space_manifests,
        ]
    }

    fn create_and_publish_directory(
        &self,
        directory: &ArtifactTreeDirectory,
        parent: &ArtifactTreeDirectory,
    ) -> Result<(), RecordFamilyCreationFailure> {
        self.tree
            .create_directory(directory)
            .map_err(RecordFamilyCreationFailure::AfterEffect)?;
        self.synchronize_created_directory_parent(parent)
    }

    fn synchronize_created_directory_parent(
        &self,
        parent: &ArtifactTreeDirectory,
    ) -> Result<(), RecordFamilyCreationFailure> {
        self.tree
            .synchronize_directory(parent)
            .map_err(RecordFamilyCreationFailure::AfterEffect)
    }
}
