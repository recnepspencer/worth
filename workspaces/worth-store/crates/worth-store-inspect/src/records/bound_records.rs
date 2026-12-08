use sha2::{Digest, Sha256};
use worth_store_physical_format::{
    PersistedRecordIdentity, RecordArtifactFile, ReleaseCustodyHeadBlockReferenceV1,
    ReleaseCustodyHeadBlockV1, ReleaseCustodyHeadDenial,
};

use super::Records;
use crate::{root::record_path, InspectionDenial as Denial};

const RELEASE_HEAD: &str = "release_custody_head";

impl Records<'_> {
    pub(crate) fn verify_root_bindings(&self) -> Result<(), Denial> {
        for anchor in self.root.manifest.record_anchor_table().iter() {
            self.verify_payload_digest(
                anchor.record(),
                anchor.record_payload_sha256(),
                "record_anchor",
            )?;
        }
        if let Some(reference) = self.root.manifest.release_custody_head_root() {
            self.visit_manifest_blocks(
                reference,
                RELEASE_HEAD,
                |reference| self.read_release_head(reference),
                ReleaseCustodyHeadBlockV1::children,
                |block| {
                    for &entry in block.entries().into_iter().flatten() {
                        for (record, digest) in [
                            (entry.descriptor_record(), entry.descriptor_frame_sha256()),
                            (entry.manifest_record(), entry.manifest_frame_sha256()),
                            (entry.reservation_record(), entry.reservation_frame_sha256()),
                        ] {
                            self.verify_payload_digest(record, digest, RELEASE_HEAD)?;
                        }
                    }
                    Ok(())
                },
            )?;
        }
        Ok(())
    }

    fn read_release_head(
        &self,
        reference: ReleaseCustodyHeadBlockReferenceV1,
    ) -> Result<ReleaseCustodyHeadBlockV1, Denial> {
        if reference.block() >= self.root.manifest.next_release_custody_head_block() {
            return Err(Denial::damaged(RELEASE_HEAD));
        }
        let path = record_path(
            "roots",
            RecordArtifactFile::ReleaseCustodyHeadBlock {
                generation: reference.generation(),
                block: reference.block(),
            },
        );
        let bytes = self.media.read(
            &path,
            self.format().page_size().bytes() as usize,
            RELEASE_HEAD,
        )?;
        let (block, format) = ReleaseCustodyHeadBlockV1::decode(
            &bytes,
            reference,
            self.root.manifest.tree_identity(),
        )
        .map_err(|denial| match denial {
            ReleaseCustodyHeadDenial::Frame(frame) => Denial::frame(RELEASE_HEAD, frame),
            _ => Denial::damaged(RELEASE_HEAD),
        })?;
        if format != self.format() {
            return Err(Denial::damaged(RELEASE_HEAD));
        }
        Ok(block)
    }

    fn verify_payload_digest(
        &self,
        record: PersistedRecordIdentity,
        expected: [u8; 32],
        subject: &'static str,
    ) -> Result<(), Denial> {
        let placement = self
            .lookup(record)?
            .ok_or_else(|| Denial::damaged(subject))?;
        let mut digest = Sha256::new();
        self.visit_payload(placement, &mut |bytes| {
            digest.update(bytes);
            Ok(())
        })?;
        if <[u8; 32]>::from(digest.finalize()) != expected {
            return Err(Denial::damaged(subject));
        }
        Ok(())
    }
}
