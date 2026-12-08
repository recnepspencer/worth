use worth_store_physical_format::{
    durable_frame_seal, CurrentPhysicalRecordPlacement, ManifestBlockReference,
    PersistedRecordIdentity, PhysicalRootRoutingBlock, RecordArtifactFile, RootRoutingBlockDenial,
};

use super::Records;
use crate::{root::record_path, InspectionDenial as Denial};

const SUBJECT: &str = "root_routing_block";

impl Records<'_> {
    pub(crate) fn lookup(
        &self,
        record: PersistedRecordIdentity,
    ) -> Result<Option<CurrentPhysicalRecordPlacement>, Denial> {
        let Some(mut reference) = self.root.manifest.routing_root() else {
            return Ok(None);
        };
        loop {
            let block = self.read_routing(reference)?;
            if let Some(entries) = block.entries() {
                let index = entries
                    .binary_search_by_key(&record, |entry| entry.record())
                    .ok();
                return Ok(index.map(|index| entries[index]));
            }
            let Some(child) = block
                .children()
                .into_iter()
                .flatten()
                .copied()
                .find(|child| child.contains(record))
            else {
                return Ok(None);
            };
            reference = child;
        }
    }

    pub(crate) fn visit_routes(
        &self,
        visit: &mut dyn FnMut(CurrentPhysicalRecordPlacement) -> Result<(), Denial>,
    ) -> Result<u64, Denial> {
        self.verify_inline_tail()?;
        let mut remaining = self.root.manifest.record_count();
        let blocks = if let Some(reference) = self.root.manifest.routing_root() {
            self.visit_manifest_blocks(
                reference,
                SUBJECT,
                |reference| self.read_routing(reference),
                PhysicalRootRoutingBlock::children,
                |block| {
                    for &placement in block.entries().into_iter().flatten() {
                        remaining = remaining
                            .checked_sub(1)
                            .ok_or_else(|| Denial::damaged("root_record_count"))?;
                        visit(placement)?;
                    }
                    Ok(())
                },
            )?
        } else {
            0
        };
        if remaining != 0 {
            return Err(Denial::damaged("root_record_count"));
        }
        Ok(blocks)
    }

    fn verify_inline_tail(&self) -> Result<(), Denial> {
        let root = &self.root.manifest;
        let Some(record) = root.last_inline_record() else {
            return Ok(());
        };
        match self.lookup(record)? {
            Some(CurrentPhysicalRecordPlacement::Inline(placement))
                if Some(placement.segment_cell()) == root.last_inline_segment() =>
            {
                Ok(())
            }
            _ => Err(Denial::damaged("inline_tail_reference")),
        }
    }

    fn read_routing(
        &self,
        reference: ManifestBlockReference,
    ) -> Result<PhysicalRootRoutingBlock, Denial> {
        let path = record_path(
            "roots",
            RecordArtifactFile::RootRoutingBlock {
                generation: reference.generation(),
                block: reference.block(),
            },
        );
        let bytes = self
            .media
            .read(&path, self.format().page_size().bytes() as usize, SUBJECT)?;
        let (block, format) =
            PhysicalRootRoutingBlock::decode(&bytes, self.root.manifest.node_capacity()).map_err(
                |denial| match denial {
                    RootRoutingBlockDenial::Frame(frame) => Denial::frame(SUBJECT, frame),
                    _ => Denial::damaged(SUBJECT),
                },
            )?;
        if format != self.format()
            || block.tree_identity() != self.root.manifest.tree_identity()
            || !block
                .reference(durable_frame_seal(&bytes).expect("decoded frame has seal"))
                .matches_selection(reference)
        {
            return Err(Denial::damaged("root_routing_reference"));
        }
        Ok(block)
    }
}
