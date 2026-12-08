use std::collections::btree_map::Entry;
use std::io::Read;
use std::sync::Arc;

use super::super::chunk_buffer::BlobChunkBuffer;
use super::super::{BlobError, BlobEtag, BlobHead, BlobKey, BlobNamespace, BlobPutOptions};
use sha2::{Digest, Sha256};
use worth_store_physical_format::PhysicalGeneration;

use super::{CatalogKey, Chunk, Manifest, MemoryBlobStore, CHUNK_BYTES};

#[must_use = "commit or abort the upload"]
pub struct MemoryBlobWriteSession<'a> {
    store: &'a MemoryBlobStore,
    namespace: BlobNamespace,
    key: BlobKey,
    options: BlobPutOptions,
    buffer: BlobChunkBuffer,
    chunks: Vec<Chunk>,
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
            buffer: BlobChunkBuffer::new(),
            chunks: Vec::new(),
        })
    }
}

impl MemoryBlobWriteSession<'_> {
    pub fn write_chunk(&mut self, bytes: &[u8]) -> Result<(), BlobError> {
        let store = self.store;
        let chunks = &mut self.chunks;
        self.buffer
            .write_chunk(bytes, &mut |chunk| store.stage_chunk(chunks, chunk))
    }

    pub fn copy_from_reader<R: Read>(&mut self, reader: &mut R) -> Result<u64, BlobError> {
        let store = self.store;
        let chunks = &mut self.chunks;
        self.buffer
            .copy_from_reader(reader, &mut |chunk| store.stage_chunk(chunks, chunk))
    }

    pub fn commit(mut self) -> Result<BlobHead, BlobError> {
        let content = self
            .buffer
            .finish(&mut |chunk| self.store.stage_chunk(&mut self.chunks, chunk))?;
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
            etag: content.etag,
            byte_len: content.byte_len,
            chunk_count: content.chunk_count,
            chunk_size: CHUNK_BYTES as u32,
            content_type: self.options.content_type,
            metadata: self.options.metadata,
            created_generation: generation,
        };
        catalog.objects.insert(
            CatalogKey::object(&head.namespace, &head.key),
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
}

impl MemoryBlobStore {
    fn stage_chunk(&self, chunks: &mut Vec<Chunk>, bytes: &[u8]) -> Result<(), BlobError> {
        let digest = BlobEtag::from_bytes(Sha256::digest(bytes).into());
        let chunk = match self.catalog().chunks.entry(digest) {
            Entry::Occupied(entry) if entry.get().as_slice() == bytes => entry.get().clone(),
            Entry::Occupied(_) => return Err(BlobError::StorageUnavailable),
            Entry::Vacant(entry) => entry.insert(Arc::new(bytes.to_vec())).clone(),
        };
        chunks.push(chunk);
        Ok(())
    }
}
