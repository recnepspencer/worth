use std::collections::btree_map::Entry;
use std::io::{self, Read};
use std::sync::Arc;

use sha2::{Digest, Sha256};
use worth_store::physical_runtime::{
    BlobError, BlobEtag, BlobHead, BlobKey, BlobNamespace, BlobPutOptions,
};
use worth_store_physical_format::PhysicalGeneration;

use super::{Chunk, Manifest, MemoryBlobStore, CHUNK_BYTES};

#[must_use = "commit or abort the upload"]
pub struct MemoryBlobWriteSession<'a> {
    store: &'a MemoryBlobStore,
    namespace: BlobNamespace,
    key: BlobKey,
    options: BlobPutOptions,
    pending: Vec<u8>,
    used: usize,
    chunks: Vec<Chunk>,
    digest: Sha256,
    size: u64,
    failed: bool,
}

impl MemoryBlobStore {
    pub fn begin_put(
        &self,
        ns: &BlobNamespace,
        key: &BlobKey,
        opts: BlobPutOptions,
    ) -> Result<MemoryBlobWriteSession<'_>, BlobError> {
        opts.validate()?;
        opts.precondition
            .check(self.catalog().get(ns, key).map(|value| value.head.etag))?;
        Ok(MemoryBlobWriteSession {
            store: self,
            namespace: ns.clone(),
            key: key.clone(),
            options: opts,
            pending: vec![0; CHUNK_BYTES],
            used: 0,
            chunks: Vec::new(),
            digest: Sha256::new(),
            size: 0,
            failed: false,
        })
    }
}

impl MemoryBlobWriteSession<'_> {
    pub fn write_chunk(&mut self, mut bytes: &[u8]) -> Result<(), BlobError> {
        self.require_writable()?;
        while !bytes.is_empty() {
            let count = bytes.len().min(CHUNK_BYTES - self.used);
            self.pending[self.used..self.used + count].copy_from_slice(&bytes[..count]);
            self.advance(count)?;
            bytes = &bytes[count..];
        }
        Ok(())
    }

    pub fn copy_from_reader<R: Read>(&mut self, reader: &mut R) -> Result<u64, BlobError> {
        self.copy_from_source(reader)
    }

    fn copy_from_source(&mut self, reader: &mut dyn Read) -> Result<u64, BlobError> {
        self.require_writable()?;
        let start = self.size;
        loop {
            match reader.read(&mut self.pending[self.used..]) {
                Ok(0) => return Ok(self.size - start),
                Ok(count) => self.advance(count)?,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => {
                    self.failed = true;
                    return Err(BlobError::SourceRead(error));
                }
            }
        }
    }

    pub fn commit(mut self) -> Result<BlobHead, BlobError> {
        self.require_writable()?;
        if self.used != 0 {
            self.stage_pending()?;
        }
        let mut catalog = self.store.catalog();
        self.options.precondition.check(
            catalog
                .get(&self.namespace, &self.key)
                .map(|manifest| manifest.head.etag),
        )?;
        let generation = catalog
            .generation
            .checked_add(1)
            .and_then(|value| PhysicalGeneration::from_raw(value).ok())
            .ok_or(BlobError::StorageUnavailable)?;
        let head = BlobHead {
            namespace: self.namespace,
            key: self.key,
            etag: BlobEtag::from_bytes(self.digest.finalize().into()),
            byte_len: self.size,
            chunk_count: self.chunks.len() as u32,
            chunk_size: CHUNK_BYTES as u32,
            content_type: self.options.content_type,
            metadata: self.options.metadata,
            created_generation: generation,
        };
        catalog
            .objects
            .entry(head.namespace.clone())
            .or_default()
            .insert(
                head.key.clone(),
                Arc::new(Manifest {
                    head: head.clone(),
                    chunks: self.chunks,
                }),
            );
        catalog.generation = generation.get();
        Ok(head)
    }

    pub fn abort(self) -> Result<(), BlobError> {
        drop(self);
        Ok(())
    }

    fn require_writable(&self) -> Result<(), BlobError> {
        if self.failed {
            Err(BlobError::UploadFailed)
        } else {
            Ok(())
        }
    }

    fn advance(&mut self, count: usize) -> Result<(), BlobError> {
        const MAX_OBJECT_BYTES: u64 = u32::MAX as u64 * CHUNK_BYTES as u64;
        let Some(size) = self
            .size
            .checked_add(count as u64)
            .filter(|size| *size <= MAX_OBJECT_BYTES)
        else {
            self.failed = true;
            return Err(BlobError::ObjectTooLarge);
        };
        self.size = size;
        self.used += count;
        if self.used == CHUNK_BYTES {
            self.stage_pending()?;
        }
        Ok(())
    }

    fn stage_pending(&mut self) -> Result<(), BlobError> {
        let bytes = &self.pending[..self.used];
        let digest = BlobEtag::from_bytes(Sha256::digest(bytes).into());
        let chunk = match self.store.catalog().chunks.entry(digest) {
            Entry::Occupied(entry) if entry.get().as_slice() == bytes => entry.get().clone(),
            Entry::Occupied(_) => {
                self.failed = true;
                return Err(BlobError::StorageUnavailable);
            }
            Entry::Vacant(entry) => entry.insert(Arc::new(bytes.to_vec())).clone(),
        };
        self.digest.update(bytes);
        self.chunks.push(chunk);
        self.used = 0;
        Ok(())
    }
}
