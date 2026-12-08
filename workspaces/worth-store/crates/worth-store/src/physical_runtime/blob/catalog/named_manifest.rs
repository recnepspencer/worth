use std::collections::BTreeMap;

use sha2::{Digest, Sha256};
use worth_store_physical_format::{PersistedRecordIdentity, PhysicalGeneration};

use crate::physical_runtime::PhysicalRecordReader;

use super::super::object_store::{address::CatalogKey, chunk_buffer::CHUNK_BYTES};
use super::super::{BlobError, BlobEtag, BlobHead};
use super::named_commit::{staged_payload, STAGED_HEADER_BYTES};
use super::named_root::{decode_locator, encode_locator, read_record};

const MAGIC: &[u8; 8] = b"WBLBMF01";
pub(super) const MAXIMUM_BYTES: usize = 1 << 20;
const MISSING_TYPE: u32 = u32::MAX;

#[derive(Clone, Copy)]
pub(super) struct ChunkTreeRoot {
    pub(super) record: PersistedRecordIdentity,
    pub(super) digest: [u8; 32],
    pub(super) session: [u8; 16],
}

pub(super) struct NamedBlobManifest {
    pub(super) head: BlobHead,
    pub(super) tree: Option<ChunkTreeRoot>,
}

impl NamedBlobManifest {
    pub(super) fn read(
        reader: &PhysicalRecordReader,
        key: &[u8],
        record: PersistedRecordIdentity,
    ) -> Result<Self, BlobError> {
        let bytes = read_record(reader, record, (MAXIMUM_BYTES + STAGED_HEADER_BYTES) as u32)?;
        Self::decode(key, staged_payload(&bytes)?)
    }

    pub(super) fn encode(&self, key: &[u8]) -> Result<Vec<u8>, BlobError> {
        let head = &self.head;
        let mut bytes = MAGIC.to_vec();
        bytes.extend_from_slice(&Sha256::digest(key));
        bytes.extend_from_slice(&head.etag.bytes());
        bytes.extend_from_slice(&head.byte_len.to_le_bytes());
        bytes.extend_from_slice(&head.created_generation.get().to_le_bytes());
        bytes.extend_from_slice(&encode_locator(self.tree.map(|tree| tree.record)));
        if let Some(tree) = self.tree {
            bytes.extend_from_slice(&tree.digest);
            bytes.extend_from_slice(&tree.session);
        }
        match &head.content_type {
            None => bytes.extend_from_slice(&MISSING_TYPE.to_le_bytes()),
            Some(content_type) => {
                let length =
                    u32::try_from(content_type.len()).map_err(|_| BlobError::ObjectTooLarge)?;
                if length as usize > MAXIMUM_BYTES.saturating_sub(bytes.len()) {
                    return Err(BlobError::ObjectTooLarge);
                }
                bytes.extend_from_slice(&length.to_le_bytes());
                bytes.extend_from_slice(content_type.as_bytes());
            }
        }
        bytes.extend_from_slice(&(head.metadata.len() as u16).to_le_bytes());
        for (key, value) in &head.metadata {
            bytes.extend_from_slice(&(key.len() as u16).to_le_bytes());
            bytes.extend_from_slice(&(value.len() as u16).to_le_bytes());
            bytes.extend_from_slice(key.as_bytes());
            bytes.extend_from_slice(value.as_bytes());
        }
        if bytes.len() > MAXIMUM_BYTES {
            return Err(BlobError::ObjectTooLarge);
        }
        Ok(bytes)
    }

    fn decode(key: &[u8], bytes: &[u8]) -> Result<Self, BlobError> {
        let err = BlobError::StorageUnavailable;
        let (namespace, object_key) = CatalogKey::decode(key)?;
        let mut bytes = bytes.strip_prefix(MAGIC).ok_or(err)?;
        let bound_key = read_field::<32>(&mut bytes)?;
        if bound_key != <[u8; 32]>::from(Sha256::digest(key)) {
            return Err(BlobError::StorageUnavailable);
        }
        let etag = BlobEtag::from_bytes(read_field(&mut bytes)?);
        let byte_len = u64::from_le_bytes(read_field(&mut bytes)?);
        let generation = u64::from_le_bytes(read_field(&mut bytes)?);
        let created_generation =
            PhysicalGeneration::from_raw(generation).map_err(|_| BlobError::StorageUnavailable)?;
        let record = decode_locator(&read_field::<24>(&mut bytes)?)?;
        if record.is_none() != (byte_len == 0) {
            return Err(BlobError::StorageUnavailable);
        }
        let tree = match record {
            Some(record) => Some(ChunkTreeRoot {
                record,
                digest: read_field(&mut bytes)?,
                session: read_field(&mut bytes)?,
            }),
            None => None,
        };
        let content_type = match u32::from_le_bytes(read_field(&mut bytes)?) {
            MISSING_TYPE => None,
            length => Some(read_string(&mut bytes, length as usize)?),
        };
        let metadata = read_metadata(&mut bytes)?;
        if !bytes.is_empty() {
            return Err(BlobError::StorageUnavailable);
        }
        let chunk_count = u32::try_from(byte_len.div_ceil(CHUNK_BYTES as u64))
            .map_err(|_| BlobError::StorageUnavailable)?;
        Ok(Self {
            head: BlobHead {
                namespace,
                key: object_key,
                etag,
                byte_len,
                chunk_count,
                chunk_size: CHUNK_BYTES as u32,
                content_type,
                metadata,
                created_generation,
            },
            tree,
        })
    }
}

fn read_metadata(bytes: &mut &[u8]) -> Result<BTreeMap<String, String>, BlobError> {
    let count = u16::from_le_bytes(read_field(bytes)?);
    let mut remaining = 8192_usize;
    let mut metadata = BTreeMap::<String, String>::new();
    for _ in 0..count {
        let key_len = usize::from(u16::from_le_bytes(read_field(bytes)?));
        let value_len = usize::from(u16::from_le_bytes(read_field(bytes)?));
        remaining = remaining
            .checked_sub(key_len + value_len)
            .ok_or(BlobError::StorageUnavailable)?;
        let key = read_string(bytes, key_len)?;
        let value = read_string(bytes, value_len)?;
        if metadata
            .last_key_value()
            .is_some_and(|(previous, _)| previous >= &key)
        {
            return Err(BlobError::StorageUnavailable);
        }
        metadata.insert(key, value);
    }
    Ok(metadata)
}

fn read_field<const N: usize>(bytes: &mut &[u8]) -> Result<[u8; N], BlobError> {
    let (field, rest) = bytes
        .split_first_chunk::<N>()
        .ok_or(BlobError::StorageUnavailable)?;
    *bytes = rest;
    Ok(*field)
}

fn read_string(bytes: &mut &[u8], length: usize) -> Result<String, BlobError> {
    let (value, rest) = bytes
        .split_at_checked(length)
        .ok_or(BlobError::StorageUnavailable)?;
    *bytes = rest;
    std::str::from_utf8(value)
        .map(str::to_owned)
        .map_err(|_| BlobError::StorageUnavailable)
}
