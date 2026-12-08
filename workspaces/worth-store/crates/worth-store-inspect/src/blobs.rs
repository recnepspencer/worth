use serde::Serialize;
use worth_store_physical_format::{
    BTreeNodeV1, BlobGenerationPublicationV1, DerivedFamilyRootDirectoryV1,
    DurableArtifactFamilyId, PersistedRecordIdentity,
};

use crate::{records::Records, InspectionDenial as Denial};

mod chunks;
mod selection;

pub use selection::BlobSelection;

const SUBJECT: &str = "blob_catalog";
const CATALOG_FAMILY_CODE: u16 = 1;

#[derive(Debug, Serialize)]
pub struct BlobEntry {
    pub object: String,
    pub generation: u64,
    pub logical_bytes: u64,
    pub chunks_verified: Option<u64>,
}

#[derive(Debug, Default, Serialize)]
pub struct BlobSummary {
    pub catalog_present: bool,
    pub matched_generations: u64,
    pub logical_bytes: u64,
}

impl Records<'_> {
    pub(crate) fn list_blobs(
        &self,
        selection: &BlobSelection,
        verify_chunks: bool,
        mut emit: impl FnMut(BlobEntry) -> Result<(), Denial>,
    ) -> Result<BlobSummary, Denial> {
        let mut summary = BlobSummary::default();
        let Some(binding) = self.root.manifest.derived_family_directory() else {
            if self.root.manifest.latest_blob_publication().is_some() {
                return Err(Denial::damaged("blob_catalog_watermark"));
            }
            return Ok(summary);
        };
        let bytes = self.read(binding.directory_record())?;
        let directory =
            DerivedFamilyRootDirectoryV1::decode(&bytes).map_err(|_| Denial::damaged(SUBJECT))?;
        if directory.indexed_through_blob_publication()
            != binding.indexed_through_blob_publication()
            || directory.indexed_through_blob_publication()
                != self.root.manifest.latest_blob_publication()
            || directory.indexed_through_quarantine() != self.root.manifest.latest_blob_quarantine()
        {
            return Err(Denial::damaged("blob_catalog_watermark"));
        }
        let Some(catalog) = directory.find(DurableArtifactFamilyId::BlobCatalog) else {
            if self.root.manifest.latest_blob_publication().is_some() {
                return Err(Denial::damaged(SUBJECT));
            }
            return Ok(summary);
        };
        summary.catalog_present = true;
        self.visit_catalog(catalog, None, self.budget / 2, &mut |publication| {
            if selection.matches(publication) {
                let chunks_verified = verify_chunks
                    .then(|| self.verify_blob(publication))
                    .transpose()?;
                summary.matched_generations += 1;
                summary.logical_bytes = summary
                    .logical_bytes
                    .checked_add(publication.total_bytes())
                    .ok_or_else(|| Denial::damaged(SUBJECT))?;
                emit(BlobEntry {
                    object: selection::hex(&publication.object()),
                    generation: publication.generation(),
                    logical_bytes: publication.total_bytes(),
                    chunks_verified,
                })?;
            }
            Ok(())
        })?;
        Ok(summary)
    }

    fn visit_catalog(
        &self,
        record: PersistedRecordIdentity,
        expected_level: Option<u8>,
        budget: usize,
        visit: &mut dyn FnMut(BlobGenerationPublicationV1) -> Result<(), Denial>,
    ) -> Result<(), Denial> {
        let budget = budget
            .checked_sub(4 * self.format().page_size().bytes() as usize)
            .ok_or_else(|| Denial::memory(SUBJECT))?;
        let bytes = self.read(record)?;
        if bytes.len() > self.format().page_size().bytes() as usize {
            return Err(Denial::damaged(SUBJECT));
        }
        let node = BTreeNodeV1::decode(&bytes).map_err(|_| Denial::damaged(SUBJECT))?;
        if node.family_code() != CATALOG_FAMILY_CODE
            || expected_level.is_some_and(|level| level != node.level())
        {
            return Err(Denial::damaged(SUBJECT));
        }
        if let Some(first) = node.first_child() {
            let level = node
                .level()
                .checked_sub(1)
                .ok_or_else(|| Denial::damaged(SUBJECT))?;
            self.visit_catalog(first, Some(level), budget, visit)?;
            for cell in node.cells() {
                let child = cell.child().ok_or_else(|| Denial::damaged(SUBJECT))?;
                self.visit_catalog(child, Some(level), budget, visit)?;
            }
        } else {
            for cell in node.cells() {
                let record = cell
                    .leaf_value()
                    .and_then(decode_record_reference)
                    .ok_or_else(|| Denial::damaged(SUBJECT))?;
                let bytes = self.read(record)?;
                let publication = BlobGenerationPublicationV1::decode(&bytes)
                    .map_err(|_| Denial::damaged("blob_publication"))?;
                if publication.store() != self.root.store.bytes()
                    || cell.key().get(..16) != Some(&publication.object())
                    || cell.key().get(16..) != Some(&publication.generation().to_be_bytes())
                {
                    return Err(Denial::damaged("blob_catalog_reference"));
                }
                visit(publication)?;
            }
        }
        Ok(())
    }
}

fn decode_record_reference(bytes: &[u8]) -> Option<PersistedRecordIdentity> {
    PersistedRecordIdentity::new(
        bytes.get(..16)?.try_into().ok()?,
        u64::from_le_bytes(bytes.get(16..)?.try_into().ok()?),
    )
}
