use sha2::{Digest, Sha256};
use worth_store_physical_format::{
    decode_blob_record, BlobChunkReuseClaimV1, BlobGenerationPublicationV1, BlobRecordV1,
    BlobTreeNodeKind, BlobTreeNodeV1, DecodedBlobChunkFrameV1, PersistedRecordIdentity,
};

use crate::{records::Records, InspectionDenial as Denial};

struct BlobVerification {
    publication: BlobGenerationPublicationV1,
    digest: Sha256,
    bytes: u64,
    chunks: u64,
}

struct TreeReference {
    record: PersistedRecordIdentity,
    digest: [u8; 32],
    bytes: u64,
    level: Option<u8>,
}

impl Records<'_> {
    pub(super) fn verify_blob(
        &self,
        publication: BlobGenerationPublicationV1,
    ) -> Result<u64, Denial> {
        let mut check = BlobVerification {
            publication,
            digest: Sha256::new(),
            bytes: 0,
            chunks: 0,
        };
        let reference = TreeReference {
            record: publication.root_record(),
            digest: publication.root_digest(),
            bytes: publication.total_bytes(),
            level: None,
        };
        self.verify_blob_tree(reference, self.budget / 4, &mut check)?;
        if check.bytes != publication.total_bytes()
            || <[u8; 32]>::from(check.digest.finalize()) != publication.logical_digest()
        {
            return Err(Denial::damaged("blob_logical_digest"));
        }
        Ok(check.chunks)
    }

    fn verify_blob_tree(
        &self,
        reference: TreeReference,
        budget: usize,
        check: &mut BlobVerification,
    ) -> Result<(), Denial> {
        let bytes = self.read(reference.record)?;
        let budget = budget
            .checked_sub(bytes.len().saturating_mul(4))
            .ok_or_else(|| Denial::memory("blob_tree"))?;
        let node = BlobTreeNodeV1::decode(&bytes).map_err(|_| damage())?;
        let occurrence = node.occurrence();
        let is_root = reference.level.is_none();
        let selected_digest = if is_root {
            node.frame_digest()
        } else {
            node.canonical_digest()
        };
        if occurrence.store() != check.publication.store()
            || occurrence.session() != check.publication.session()
            || selected_digest != reference.digest
            || node.covered_bytes() != reference.bytes
            || reference
                .level
                .is_some_and(|level| occurrence.level() != level)
            || (is_root && occurrence.index() != 0)
        {
            return Err(damage());
        }
        for entry in node.entries() {
            match occurrence.kind() {
                BlobTreeNodeKind::Leaf => self.verify_blob_chunk(
                    entry.record(),
                    entry.digest(),
                    entry.covered_bytes(),
                    check,
                )?,
                BlobTreeNodeKind::Interior => {
                    let level = occurrence.level().checked_sub(1).ok_or_else(damage)?;
                    self.verify_blob_tree(
                        TreeReference {
                            record: entry.record(),
                            digest: entry.digest(),
                            bytes: entry.covered_bytes(),
                            level: Some(level),
                        },
                        budget,
                        check,
                    )?;
                }
            }
        }
        Ok(())
    }

    fn verify_blob_chunk(
        &self,
        record: PersistedRecordIdentity,
        digest: [u8; 32],
        length: u64,
        check: &mut BlobVerification,
    ) -> Result<(), Denial> {
        let bytes = self.read(record)?;
        match decode_blob_record(&bytes).map_err(|_| damage())? {
            BlobRecordV1::Chunk(chunk) => check.push(
                &chunk,
                digest,
                length,
                check.publication.session(),
                check.chunks,
            ),
            BlobRecordV1::ChunkReuseClaim(claim) => {
                let source = self.read(claim.source_publication())?;
                let source = BlobGenerationPublicationV1::decode(&source).map_err(|_| damage())?;
                self.verify_reused_chunk(claim, source, digest, length, check)
            }
            BlobRecordV1::ChunkReuseClaimV2(claim) => self.verify_reused_chunk(
                claim.claim(),
                claim.source_publication(),
                digest,
                length,
                check,
            ),
            _ => Err(damage()),
        }
    }

    fn verify_reused_chunk(
        &self,
        claim: BlobChunkReuseClaimV1,
        source: BlobGenerationPublicationV1,
        digest: [u8; 32],
        length: u64,
        check: &mut BlobVerification,
    ) -> Result<(), Denial> {
        if claim.store() != check.publication.store()
            || claim.scope() != check.publication.key_scope()
            || claim.destination_session() != check.publication.session()
            || claim.destination_ordinal() != check.chunks
            || claim.stored_digest() != digest
            || u64::from(claim.chunk_length()) != length
            || claim.chunk_size() != check.publication.chunk_size()
        {
            return Err(damage());
        }
        let start = claim
            .source_ordinal()
            .checked_mul(u64::from(claim.chunk_size()))
            .filter(|&start| start < source.total_bytes())
            .ok_or_else(damage)?;
        if source.store() != claim.store()
            || source.key_scope() != claim.scope()
            || source.chunk_size() != claim.chunk_size()
            || (source.total_bytes() - start).min(u64::from(source.chunk_size())) != length
        {
            return Err(damage());
        }
        let bytes = self.read(claim.selected_chunk())?;
        let chunk = DecodedBlobChunkFrameV1::decode(&bytes).map_err(|_| damage())?;
        check.push(
            &chunk,
            digest,
            length,
            source.session(),
            claim.source_ordinal(),
        )
    }
}

impl BlobVerification {
    fn push(
        &mut self,
        chunk: &DecodedBlobChunkFrameV1<'_>,
        digest: [u8; 32],
        length: u64,
        session: [u8; 16],
        ordinal: u64,
    ) -> Result<(), Denial> {
        let occurrence = chunk.occurrence();
        let expected = (self.publication.total_bytes() - self.bytes)
            .min(u64::from(self.publication.chunk_size()));
        if occurrence.store() != self.publication.store()
            || occurrence.session() != session
            || occurrence.ordinal() != ordinal
            || chunk.chunk_size() != self.publication.chunk_size()
            || chunk.stored_digest() != digest
            || chunk.bytes().len() as u64 != length
            || length != expected
        {
            return Err(damage());
        }
        self.digest.update(chunk.bytes());
        self.bytes += length;
        self.chunks += 1;
        Ok(())
    }
}

fn damage() -> Denial {
    Denial::damaged("blob_chunk_tree")
}
