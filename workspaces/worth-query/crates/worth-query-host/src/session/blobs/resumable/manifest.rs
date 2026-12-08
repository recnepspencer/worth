use std::collections::BTreeMap;
use std::io::Read;

use sha2::{Digest, Sha256};
use worth_runtime_world::facade::BlobStaging;

use crate::application_home::storage::{
    BlobError, BlobEtag, BlobKey, BlobPutOptions, BlobStore, BlobWritePrecondition,
};

use super::super::{staging_namespace, BlobAccessDenial};

const MANIFEST_PREFIX: &str = "resumable/manifest/";
const SEGMENT_PREFIX: &str = "resumable/segment/";
const MAGIC: &[u8; 8] = b"WRUPLD01";
const LENGTH: usize = 101;
const INVENTORY_LIMIT: usize = 1025;
pub(super) const MAX_SEGMENTS: u32 = 1024;

#[derive(Clone, Copy)]
pub(super) struct Manifest {
    pub(super) principal: [u8; 32],
    pub(super) token_digest: [u8; 32],
    pub(super) expires_ns: u64,
    pub(super) maximum: u64,
    pub(super) offset: u64,
    pub(super) segments: u32,
    pub(super) exact_length: bool,
    pub(super) deleting: bool,
}

impl Manifest {
    fn encode(self) -> [u8; LENGTH] {
        let mut bytes = [0; LENGTH];
        bytes[..8].copy_from_slice(MAGIC);
        bytes[8..40].copy_from_slice(&self.principal);
        bytes[40..72].copy_from_slice(&self.token_digest);
        bytes[72..80].copy_from_slice(&self.expires_ns.to_le_bytes());
        bytes[80..88].copy_from_slice(&self.maximum.to_le_bytes());
        bytes[88..96].copy_from_slice(&self.offset.to_le_bytes());
        bytes[96..100].copy_from_slice(&self.segments.to_le_bytes());
        bytes[100] = u8::from(self.exact_length) | (u8::from(self.deleting) << 1);
        bytes
    }

    fn decode(bytes: [u8; LENGTH]) -> Result<Self, BlobError> {
        let value = Self {
            principal: bytes[8..40].try_into().unwrap(),
            token_digest: bytes[40..72].try_into().unwrap(),
            expires_ns: u64::from_le_bytes(bytes[72..80].try_into().unwrap()),
            maximum: u64::from_le_bytes(bytes[80..88].try_into().unwrap()),
            offset: u64::from_le_bytes(bytes[88..96].try_into().unwrap()),
            segments: u32::from_le_bytes(bytes[96..100].try_into().unwrap()),
            exact_length: bytes[100] & 1 != 0,
            deleting: bytes[100] & 2 != 0,
        };
        if &bytes[..8] != MAGIC
            || bytes[100] > 3
            || value.maximum == 0
            || value.offset > value.maximum
            || value.segments > MAX_SEGMENTS
            || value.offset < u64::from(value.segments)
        {
            return Err(BlobError::StorageUnavailable);
        }
        Ok(value)
    }
}

pub(super) fn read_manifest(
    store: &BlobStore<'_>,
    id: &[u8; 16],
) -> Result<Option<(Manifest, BlobEtag)>, BlobError> {
    let Some(mut read) = store.open_read(&staging_namespace(), &manifest_key(id))? else {
        return Ok(None);
    };
    if read.head().byte_len != LENGTH as u64 {
        return Err(BlobError::StorageUnavailable);
    }
    let mut bytes = [0; LENGTH];
    read.read_exact(&mut bytes).map_err(BlobError::SourceRead)?;
    Ok(Some((Manifest::decode(bytes)?, read.head().etag)))
}

pub(super) fn write_manifest(
    store: &BlobStore<'_>,
    id: &[u8; 16],
    manifest: Manifest,
    precondition: BlobWritePrecondition,
) -> Result<(), BlobError> {
    store.put(
        &staging_namespace(),
        &manifest_key(id),
        &manifest.encode(),
        BlobPutOptions {
            precondition,
            ..BlobPutOptions::default()
        },
    )?;
    Ok(())
}

// A crash before manifest selection can leave exactly its next segment
// selected. Its deterministic position makes retry and deletion complete.
pub(super) fn delete_upload(
    store: &BlobStore<'_>,
    id: &[u8; 16],
    mut manifest: Manifest,
    etag: BlobEtag,
) -> Result<(), BlobError> {
    if !manifest.deleting {
        manifest.deleting = true;
        write_manifest(
            store,
            id,
            manifest,
            BlobWritePrecondition::IfEtagMatches(etag),
        )?;
    }
    for index in 0..=manifest.segments {
        store.delete(&staging_namespace(), &segment_key(id, index))?;
    }
    store.delete(&staging_namespace(), &manifest_key(id))?;
    Ok(())
}

pub(in crate::session::blobs) fn restore(
    world: &BlobStaging,
    store: &BlobStore<'_>,
) -> Result<(), BlobAccessDenial> {
    world.restore_resumables(|| {
        let page =
            store.list_prefix(&staging_namespace(), MANIFEST_PREFIX, None, INVENTORY_LIMIT)?;
        if page.next_cursor.is_some() {
            return Err(BlobError::StorageUnavailable.into());
        }
        let mut inventory = BTreeMap::new();
        for head in page.items {
            let id = head
                .key
                .as_str()
                .strip_prefix(MANIFEST_PREFIX)
                .and_then(decode_hex)
                .ok_or(BlobError::StorageUnavailable)?;
            let (manifest, _) = read_manifest(store, &id)?.ok_or(BlobError::StorageUnavailable)?;
            inventory.insert(id, manifest.maximum);
        }
        Ok(inventory)
    })
}

pub(in crate::session::blobs) fn is_resumable(key: &BlobKey) -> bool {
    key.as_str().starts_with(MANIFEST_PREFIX) || key.as_str().starts_with(SEGMENT_PREFIX)
}

pub(super) fn segment_key(id: &[u8; 16], index: u32) -> BlobKey {
    BlobKey::parse(&format!("{SEGMENT_PREFIX}{}/{index:08x}", hex(id)))
        .expect("bounded segment key")
}

fn manifest_key(id: &[u8; 16]) -> BlobKey {
    BlobKey::parse(&format!("{MANIFEST_PREFIX}{}", hex(id))).expect("bounded manifest key")
}

pub(super) fn token_digest(bytes: [u8; 32]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

pub(super) fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;

    let mut result = String::with_capacity(2 * bytes.len());
    for byte in bytes {
        write!(&mut result, "{byte:02x}").expect("writing a String is infallible");
    }
    result
}

pub(super) fn decode_hex<const N: usize>(text: &str) -> Option<[u8; N]> {
    if text.len() != 2 * N {
        return None;
    }
    let mut bytes = [0; N];
    for (slot, pair) in bytes.iter_mut().zip(text.as_bytes().chunks_exact(2)) {
        let digit = |byte| match byte {
            b'0'..=b'9' => Some(byte - b'0'),
            b'a'..=b'f' => Some(byte - b'a' + 10),
            _ => None,
        };
        *slot = (digit(pair[0])? << 4) | digit(pair[1])?;
    }
    Some(bytes)
}
