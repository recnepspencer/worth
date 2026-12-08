use sha2::{Digest, Sha256};
use worth_store_physical_format::{BlobTreeEntryV1, PersistedRecordIdentity};

use crate::physical_runtime::PhysicalRecordReader;

use super::super::{object_store::chunk_buffer::CHUNK_BYTES, BlobError};
use super::named_commit::{staged_payload, CatalogCommit, STAGED_HEADER_BYTES};
use super::named_index::NamedIndex;
use super::named_root::{decode_locator, encode_locator, read_record, NamedCatalogRoots};

pub(super) struct ChunkCustody {
    pub(super) record: PersistedRecordIdentity,
    pub(super) references: u64,
    pub(super) bytes: u32,
}

impl ChunkCustody {
    pub(super) fn find(
        reader: &PhysicalRecordReader,
        root: Option<PersistedRecordIdentity>,
        digest: &[u8; 32],
    ) -> Result<Option<Self>, BlobError> {
        NamedIndex::Chunks
            .point(reader, root, digest)?
            .as_deref()
            .map(Self::decode)
            .transpose()
    }

    pub(super) fn encode(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(36);
        bytes.extend_from_slice(&encode_locator(Some(self.record)));
        bytes.extend_from_slice(&self.references.to_le_bytes());
        bytes.extend_from_slice(&self.bytes.to_le_bytes());
        bytes
    }

    pub(super) fn decode(bytes: &[u8]) -> Result<Self, BlobError> {
        if bytes.len() != 36 {
            return Err(BlobError::StorageUnavailable);
        }
        let record = decode_locator(&bytes[..24])?.ok_or(BlobError::StorageUnavailable)?;
        let references = u64::from_le_bytes(bytes[24..32].try_into().expect("fixed-width count"));
        let bytes = u32::from_le_bytes(bytes[32..36].try_into().expect("fixed-width length"));
        if !(1..=CHUNK_BYTES as u32).contains(&bytes) {
            return Err(BlobError::StorageUnavailable);
        }
        Ok(Self {
            record,
            references,
            bytes,
        })
    }
}

pub(super) fn stage_chunk(
    mut commit: CatalogCommit<'_>,
    bytes: &[u8],
) -> Result<BlobTreeEntryV1, BlobError> {
    let reader = commit.reader()?;
    let mut roots = NamedCatalogRoots::load(&reader)?;
    let digest: [u8; 32] = Sha256::digest(bytes).into();
    let existing = ChunkCustody::find(&reader, roots.chunks, &digest)?;
    if let Some(chunk) = existing {
        let record = load_chunk_frame(&reader, chunk.record)?;
        if staged_payload(&record)? != bytes {
            return Err(BlobError::StorageUnavailable);
        }
        return chunk_entry(digest, chunk.record, chunk.bytes as u64);
    }
    drop(reader);
    let record = commit.stage(bytes)?;
    let chunk = ChunkCustody {
        record,
        references: 0,
        bytes: bytes.len() as u32,
    };
    let mut replaced = Vec::new();
    NamedIndex::Chunks.insert(
        &mut commit,
        &mut roots.chunks,
        &mut replaced,
        digest.to_vec(),
        chunk.encode(),
    )?;
    commit.publish(roots, replaced)?;
    chunk_entry(digest, record, bytes.len() as u64)
}

pub(super) fn load_chunk_frame(
    reader: &PhysicalRecordReader,
    record: PersistedRecordIdentity,
) -> Result<Vec<u8>, BlobError> {
    read_record(reader, record, (CHUNK_BYTES + STAGED_HEADER_BYTES) as u32)
}

fn chunk_entry(
    digest: [u8; 32],
    record: PersistedRecordIdentity,
    bytes: u64,
) -> Result<BlobTreeEntryV1, BlobError> {
    BlobTreeEntryV1::new(digest, record, bytes).map_err(|_| BlobError::StorageUnavailable)
}
