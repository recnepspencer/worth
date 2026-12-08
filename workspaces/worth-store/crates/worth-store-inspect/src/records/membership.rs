use worth_store_physical_format::{
    decode_inline_record, durable_frame_seal, inspect_inline_page, inspect_inline_page_records,
    DurableInlineRecordPlacement, InlinePageDenial, PhysicalSegmentMembershipBlock,
    RecordArtifactFile, RecordSegmentPageManifestEntry, SegmentManifestBlockReference,
    SegmentMembershipBlockDenial, SegmentPageKey,
};

use super::Records;
use crate::{root::record_path, InspectionDenial as Denial};

const SUBJECT: &str = "segment_membership";

impl Records<'_> {
    pub(super) fn visit_inline(
        &self,
        placement: DurableInlineRecordPlacement,
        visit: &mut dyn FnMut(&[u8]) -> Result<(), Denial>,
    ) -> Result<(), Denial> {
        let entry =
            self.segment_entry(SegmentPageKey::new(placement.segment(), placement.page()))?;
        if entry.page_cell() != placement.page_cell()
            || entry.data_segment_cell() != placement.segment_cell()
            || entry.data_page_count() > placement.segment_page_capacity()
        {
            return Err(Denial::damaged("inline_record_placement"));
        }
        let bytes = self.read_page(entry)?;
        let (range, format) = decode_inline_record(
            &bytes,
            placement.record(),
            placement.page_cell(),
            placement.slot_cell(),
        )
        .map_err(inline_denial)?;
        let payload = &bytes[range.range()];
        if format != self.format() || payload.len() as u64 != placement.payload_bytes() {
            return Err(Denial::damaged("inline_record_placement"));
        }
        visit(payload)
    }

    pub(crate) fn verify_membership(&self) -> Result<(), Denial> {
        self.visit_segment_pages(&mut |_| Ok(())).map(|_| ())
    }

    pub(crate) fn visit_segment_pages(
        &self,
        visit: &mut dyn FnMut(RecordSegmentPageManifestEntry) -> Result<(), Denial>,
    ) -> Result<u64, Denial> {
        match self.root.manifest.segment_root() {
            Some(reference) => self.visit_manifest_blocks(
                reference,
                SUBJECT,
                |reference| self.read_membership(reference),
                PhysicalSegmentMembershipBlock::children,
                |block| {
                    for &entry in block.entries().into_iter().flatten() {
                        self.verify_page(entry)?;
                        visit(entry)?;
                    }
                    Ok(())
                },
            ),
            None => Ok(0),
        }
    }

    fn verify_page(&self, entry: RecordSegmentPageManifestEntry) -> Result<(), Denial> {
        let bytes = self.read_page(entry)?;
        let geometry = inspect_inline_page(self.format(), &bytes).map_err(inline_denial)?;
        if geometry.page_cell() != entry.page_cell() {
            return Err(Denial::damaged("segment_page_reference"));
        }
        // A page may retain slots removed from the selected routing tree. Its
        // physical envelope and every slot still need to decode.
        inspect_inline_page_records(self.format(), &bytes).map_err(inline_denial)?;
        Ok(())
    }

    fn segment_entry(&self, key: SegmentPageKey) -> Result<RecordSegmentPageManifestEntry, Denial> {
        let missing = || Denial::damaged("segment_page_reference");
        let mut reference = self.root.manifest.segment_root().ok_or_else(missing)?;
        loop {
            let block = self.read_membership(reference)?;
            if let Some(entries) = block.entries() {
                let index = entries
                    .binary_search_by_key(&key, |entry| {
                        SegmentPageKey::new(entry.page_cell().segment_id(), entry.page())
                    })
                    .map_err(|_| missing())?;
                return Ok(entries[index]);
            }
            reference = block
                .children()
                .into_iter()
                .flatten()
                .copied()
                .find(|child| child.contains(key))
                .ok_or_else(missing)?;
        }
    }

    fn read_membership(
        &self,
        reference: SegmentManifestBlockReference,
    ) -> Result<PhysicalSegmentMembershipBlock, Denial> {
        let path = record_path(
            "segment-manifests",
            RecordArtifactFile::SegmentMembershipBlock {
                generation: reference.generation(),
                block: reference.block(),
            },
        );
        let bytes = self
            .media
            .read(&path, self.format().page_size().bytes() as usize, SUBJECT)?;
        let (block, format) =
            PhysicalSegmentMembershipBlock::decode(&bytes, self.root.manifest.node_capacity())
                .map_err(|denial| match denial {
                    SegmentMembershipBlockDenial::Frame(frame) => Denial::frame(SUBJECT, frame),
                    _ => Denial::damaged(SUBJECT),
                })?;
        if format != self.format()
            || block.tree_identity() != self.root.manifest.tree_identity()
            || block.reference(durable_frame_seal(&bytes).expect("decoded frame has seal"))
                != reference
        {
            return Err(Denial::damaged("segment_membership_reference"));
        }
        Ok(block)
    }

    fn read_page(&self, entry: RecordSegmentPageManifestEntry) -> Result<Vec<u8>, Denial> {
        let page_bytes = self.format().page_size().bytes();
        let path = record_path(
            "segments",
            RecordArtifactFile::Segment {
                segment: entry.page_cell().segment_id().get(),
                generation: entry.data_generation(),
            },
        );
        let mut file = self.media.artifact(&path, "inline_page")?;
        if file.len() != u64::from(entry.data_page_count()) * u64::from(page_bytes) {
            return Err(Denial::damaged("segment_file_length"));
        }
        let bytes = file.read_at(
            u64::from(entry.frame_index()) * u64::from(page_bytes),
            page_bytes as usize,
            self.budget / 4,
        )?;
        file.finish()?;
        Ok(bytes)
    }
}

fn inline_denial(denial: InlinePageDenial) -> Denial {
    match denial {
        InlinePageDenial::Frame(frame) => Denial::frame("inline_page", frame),
        _ => Denial::damaged("inline_page"),
    }
}
