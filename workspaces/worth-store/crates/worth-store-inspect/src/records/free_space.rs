use worth_store_physical_format::{
    durable_artifact_checksum, durable_frame_seal, DurableFreeSpaceManifestHeader,
    FreeSpaceBlockReference, FreeSpaceRoutingDenial, PhysicalFreeSpaceMembershipBlock,
    RecordArtifactFile, RecordFreeSpaceManifestEntry,
};

use super::Records;
use crate::{root::record_path, InspectionDenial as Denial};

const SUBJECT: &str = "free_space_manifest";
const DIRECTORY: &str = "free-space";

impl Records<'_> {
    pub(crate) fn visit_free_space(
        &self,
        visit: &mut dyn FnMut(RecordFreeSpaceManifestEntry) -> Result<(), Denial>,
    ) -> Result<u64, Denial> {
        let header = self.free_space_header()?;
        let mut remaining = header.entry_count();
        let blocks = if let Some(reference) = header.root() {
            self.visit_manifest_blocks(
                reference,
                SUBJECT,
                |reference| self.read_free_space_block(&header, reference),
                PhysicalFreeSpaceMembershipBlock::children,
                |block| {
                    for &entry in block.entries().into_iter().flatten() {
                        remaining = remaining
                            .checked_sub(1)
                            .ok_or_else(|| Denial::damaged("free_space_entry_count"))?;
                        visit(entry)?;
                    }
                    Ok(())
                },
            )?
        } else {
            0
        };
        if remaining != 0 {
            return Err(Denial::damaged("free_space_entry_count"));
        }
        Ok(blocks)
    }

    pub(super) fn free_space_header(&self) -> Result<DurableFreeSpaceManifestHeader, Denial> {
        let root = &self.root.manifest;
        let path = record_path(
            DIRECTORY,
            RecordArtifactFile::FreeSpaceManifest {
                generation: root.generation(),
            },
        );
        let bytes = self
            .media
            .read(&path, self.format().page_size().bytes() as usize, SUBJECT)?;
        let (header, format) = DurableFreeSpaceManifestHeader::decode(&bytes, root.node_capacity())
            .map_err(free_space_denial)?;
        if format != self.format()
            || header.generation() != root.generation()
            || header.tree_identity() != root.tree_identity()
            || header.root() != root.free_space_root()
            || durable_artifact_checksum(&bytes) != root.free_space_checksum()
        {
            return Err(Denial::damaged("free_space_reference"));
        }
        Ok(header)
    }

    fn read_free_space_block(
        &self,
        header: &DurableFreeSpaceManifestHeader,
        reference: FreeSpaceBlockReference,
    ) -> Result<PhysicalFreeSpaceMembershipBlock, Denial> {
        let path = record_path(
            DIRECTORY,
            RecordArtifactFile::FreeSpaceMembershipBlock {
                generation: reference.generation(),
                block: reference.block(),
            },
        );
        let bytes = self
            .media
            .read(&path, self.format().page_size().bytes() as usize, SUBJECT)?;
        let (block, format) =
            PhysicalFreeSpaceMembershipBlock::decode(&bytes, header.node_capacity())
                .map_err(free_space_denial)?;
        if format != self.format()
            || block.tree_identity() != header.tree_identity()
            || block.reference(durable_frame_seal(&bytes).expect("decoded frame has seal"))
                != reference
        {
            return Err(Denial::damaged("free_space_block_reference"));
        }
        Ok(block)
    }
}

fn free_space_denial(denial: FreeSpaceRoutingDenial) -> Denial {
    match denial {
        FreeSpaceRoutingDenial::Frame(frame) => Denial::frame(SUBJECT, frame),
        _ => Denial::damaged(SUBJECT),
    }
}
