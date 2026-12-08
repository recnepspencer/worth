use sha2::{Digest, Sha256};
use worth_store_physical_format::{PersistedRecordIdentity, RecordAnchor, RecordAnchorName};

use crate::physical_runtime::{
    PhysicalRecordId, PhysicalRecordReader, RecordByteLimit, RecordReadLimits,
};

use super::super::BlobError;
use super::named_commit::named_scratch_anchor;
use super::named_index::NamedIndex;

const MAGIC: &[u8; 8] = b"WBLBRT01";
const LOCATOR_BYTES: usize = 24;
const ROOT_BYTES: usize = MAGIC.len() + 2 * LOCATOR_BYTES;

pub(super) fn named_catalog_anchor() -> RecordAnchorName {
    RecordAnchorName::new("store.named-blob-catalog").expect("static Store anchor name")
}

pub(in crate::physical_runtime) fn is_named_blob_anchor(name: RecordAnchorName) -> bool {
    name == named_catalog_anchor() || name == named_scratch_anchor()
}

pub(in crate::physical_runtime) fn verify_named_catalog(
    reader: &PhysicalRecordReader,
) -> Result<(), BlobError> {
    let roots = NamedCatalogRoots::load(reader)?;
    for (index, root) in [
        (NamedIndex::Objects, roots.objects),
        (NamedIndex::Chunks, roots.chunks),
    ] {
        if let Some(root) = root {
            index.read_node(reader, root)?;
        }
    }
    Ok(())
}

#[derive(Default, Clone, Copy)]
pub(super) struct NamedCatalogRoots {
    pub(super) objects: Option<PersistedRecordIdentity>,
    pub(super) chunks: Option<PersistedRecordIdentity>,
}

impl NamedCatalogRoots {
    pub(super) fn load(reader: &PhysicalRecordReader) -> Result<Self, BlobError> {
        let Some(anchor) = reader.selected_record_anchors().get(named_catalog_anchor()) else {
            return Ok(Self::default());
        };
        let bytes = read_anchor(reader, anchor, ROOT_BYTES as u32)?;
        let Some(bytes) = bytes.strip_prefix(MAGIC) else {
            return Err(BlobError::StorageUnavailable);
        };
        if bytes.len() != 2 * LOCATOR_BYTES {
            return Err(BlobError::StorageUnavailable);
        }
        Ok(Self {
            objects: decode_locator(&bytes[..LOCATOR_BYTES])?,
            chunks: decode_locator(&bytes[LOCATOR_BYTES..])?,
        })
    }

    pub(super) fn encode(self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(ROOT_BYTES);
        bytes.extend_from_slice(MAGIC);
        bytes.extend_from_slice(&encode_locator(self.objects));
        bytes.extend_from_slice(&encode_locator(self.chunks));
        bytes
    }
}

pub(super) fn encode_locator(record: Option<PersistedRecordIdentity>) -> [u8; LOCATOR_BYTES] {
    let mut bytes = [0; LOCATOR_BYTES];
    if let Some(record) = record {
        bytes[..16].copy_from_slice(&record.allocation_epoch());
        bytes[16..].copy_from_slice(&record.ordinal().to_le_bytes());
    }
    bytes
}

pub(super) fn decode_locator(bytes: &[u8]) -> Result<Option<PersistedRecordIdentity>, BlobError> {
    let bytes: [u8; LOCATOR_BYTES] = bytes
        .try_into()
        .map_err(|_| BlobError::StorageUnavailable)?;
    if bytes == [0; LOCATOR_BYTES] {
        return Ok(None);
    }
    super::btree::decode_leaf_record(&bytes)
        .map(Some)
        .map_err(|_| BlobError::StorageUnavailable)
}

pub(super) fn read_anchor(
    reader: &PhysicalRecordReader,
    anchor: RecordAnchor,
    maximum: u32,
) -> Result<Vec<u8>, BlobError> {
    let bytes = read_record(reader, anchor.record(), maximum)?;
    if <[u8; 32]>::from(Sha256::digest(&bytes)) != anchor.record_payload_sha256() {
        return Err(BlobError::StorageUnavailable);
    }
    Ok(bytes)
}

pub(super) fn read_record(
    reader: &PhysicalRecordReader,
    record: PersistedRecordIdentity,
    maximum: u32,
) -> Result<Vec<u8>, BlobError> {
    let limit = RecordByteLimit::new(maximum).ok_or(BlobError::StorageUnavailable)?;
    let mut session = reader
        .open(
            PhysicalRecordId::from_persisted(record),
            RecordReadLimits::new(limit),
        )
        .map_err(|_| BlobError::StorageUnavailable)?;
    let mut bytes = Vec::new();
    while let Some(chunk) = session
        .next_chunk()
        .map_err(|_| BlobError::StorageUnavailable)?
    {
        bytes.extend_from_slice(chunk.bytes());
    }
    Ok(bytes)
}
