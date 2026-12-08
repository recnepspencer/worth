use worth_store_physical_backend::{ArtifactTreeFailure, QualifiedFilesystemMedia};
use worth_store_physical_format::RecordArtifactFile;

use super::{
    artifact_tree::{PhysicalRecordArtifactTree, RecordFamilyInventory},
    frame_loading::{ExactFrameSourceExtent, FrameLoadFailure, LoadedPhysicalFrame},
    frame_ports::RecordFramePorts,
    record_frame_reader::RecordFrameReader,
    RecordFrameAccess,
};

pub(in crate::physical_runtime::record_serving) struct ServingRecordArtifacts<'media> {
    tree: PhysicalRecordArtifactTree<'media>,
    reader: RecordFrameReader<'media>,
}

impl<'media> ServingRecordArtifacts<'media> {
    pub(in crate::physical_runtime::record_serving) fn resident_admission_context(
        &self,
    ) -> Option<crate::physical_runtime::integrity::ResidentAdmissionContext<'_>> {
        self.reader.resident_admission_context()
    }

    pub(in crate::physical_runtime::record_serving) fn take_carried_inline_page(
        &self,
    ) -> Option<crate::physical_runtime::integrity::CarriedInlinePageAdmission> {
        self.reader.take_carried_inline_page()
    }

    pub(in crate::physical_runtime::record_serving) fn new(
        media: &'media QualifiedFilesystemMedia,
        loader: &'media RecordFramePorts,
    ) -> Self {
        Self {
            tree: PhysicalRecordArtifactTree::new(media),
            reader: RecordFrameReader::bootstrap(media, loader),
        }
    }

    pub(in crate::physical_runtime::record_serving) fn serving(
        media: &'media QualifiedFilesystemMedia,
        residency: RecordFrameAccess,
    ) -> Self {
        Self {
            tree: PhysicalRecordArtifactTree::new(media),
            reader: RecordFrameReader::serving(residency),
        }
    }

    pub(in crate::physical_runtime::record_serving) fn inventory(
        &self,
    ) -> Result<RecordFamilyInventory, ArtifactTreeFailure> {
        self.tree.inventory()
    }

    pub(in crate::physical_runtime::record_serving) fn has_staging_residue(
        &self,
    ) -> Result<bool, ArtifactTreeFailure> {
        self.tree.has_staging_residue()
    }

    pub(in crate::physical_runtime::record_serving) fn file_exists(
        &self,
        artifact: RecordArtifactFile,
    ) -> Result<bool, ArtifactTreeFailure> {
        self.tree.file_exists(artifact)
    }

    /// Generations of every root manifest on media, from one directory
    /// listing; routing and custody blocks in the same directory are skipped.
    pub(in crate::physical_runtime::record_serving) fn root_manifest_generations(
        &self,
        limit: usize,
    ) -> Result<std::collections::BTreeSet<u64>, ArtifactTreeFailure> {
        let mut roots = std::collections::BTreeSet::new();
        self.tree.visit_root_directory(limit, |name| {
            let Some(raw) = name
                .strip_prefix("root-")
                .and_then(|rest| rest.strip_suffix(".manifest"))
            else {
                return;
            };
            if raw.len() == 16
                && raw
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
                && let Ok(generation) = u64::from_str_radix(raw, 16)
            {
                roots.insert(generation);
            }
        })?;
        Ok(roots)
    }

    /// Bytes a displaced generation still occupies, or `None` once retirement
    /// removed every file it owned.
    pub(in crate::physical_runtime::record_serving) fn retained_bytes(
        &self,
        artifact: crate::physical_runtime::durability::RetiredArtifact,
    ) -> Result<Option<u64>, ArtifactTreeFailure> {
        let mut retained = None;
        for file in artifact.files() {
            if self.tree.file_exists(file)? {
                let bytes = self.tree.file_length(file)?;
                retained = Some(retained.unwrap_or(0_u64).saturating_add(bytes));
            }
        }
        Ok(retained)
    }

    pub(in crate::physical_runtime::record_serving) fn load_exact(
        &self,
        allocation: &crate::physical_runtime::cache::staging::OperationAllocationGrant,
        artifact: RecordArtifactFile,
        offset: u64,
        length: u32,
        source_extent: ExactFrameSourceExtent,
    ) -> Result<LoadedPhysicalFrame, FrameLoadFailure> {
        self.reader
            .load_exact(allocation, artifact, offset, length, source_extent)
    }

    pub(in crate::physical_runtime::record_serving) fn load_bounded(
        &self,
        allocation: &crate::physical_runtime::cache::staging::OperationAllocationGrant,
        artifact: RecordArtifactFile,
        limit: u32,
    ) -> Result<LoadedPhysicalFrame, FrameLoadFailure> {
        self.reader.load_bounded(allocation, artifact, limit)
    }
}
