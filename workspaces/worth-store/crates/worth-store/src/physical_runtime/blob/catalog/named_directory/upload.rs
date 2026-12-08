use std::collections::BTreeMap;
use std::io::Read;

use worth_store_physical_format::{BlobTreeEntryV1, PersistedRecordIdentity};

use crate::physical_runtime::blob::object_store::chunk_buffer::{
    BlobChunkBuffer, CompletedBlobContent, CHUNK_BYTES,
};
use crate::physical_runtime::blob::{BlobError, BlobHead, BlobKey, BlobNamespace, BlobPutOptions};
use crate::physical_runtime::PhysicalRecordReader;

use super::super::maintenance::ExistingCellEdit;
use super::super::named_chunks::{build_tree, visit_chunks};
use super::super::named_commit::CatalogCommit;
use super::super::named_dedupe::{stage_chunk, ChunkCustody};
use super::super::named_index::NamedIndex;
use super::super::named_manifest::NamedBlobManifest;
use super::super::named_root::{encode_locator, NamedCatalogRoots};
use super::{selected_manifest, BlobHold, CatalogKey, DirectoryBlobStore};

#[must_use = "commit or abort the upload"]
pub struct DirectoryBlobWriteSession<'runtime> {
    store: DirectoryBlobStore<'runtime>,
    namespace: BlobNamespace,
    key: BlobKey,
    options: BlobPutOptions,
    buffer: BlobChunkBuffer,
    chunks: Vec<BlobTreeEntryV1>,
    _hold: BlobHold<'runtime>,
}

impl<'runtime> DirectoryBlobStore<'runtime> {
    pub fn begin_put(
        &self,
        ns: &BlobNamespace,
        key: &BlobKey,
        options: BlobPutOptions,
    ) -> Result<DirectoryBlobWriteSession<'runtime>, BlobError> {
        options.validate()?;
        let (reader, hold) = self.held_reader()?;
        let roots = NamedCatalogRoots::load(&reader)?;
        let address = CatalogKey::object(ns, key);
        let current = selected_manifest(&reader, roots.objects, address.as_bytes())?;
        options
            .precondition
            .check(current.map(|(_, manifest)| manifest.head.etag))?;
        Ok(DirectoryBlobWriteSession {
            store: *self,
            namespace: ns.clone(),
            key: key.clone(),
            options,
            buffer: BlobChunkBuffer::new(),
            chunks: Vec::new(),
            _hold: hold,
        })
    }

    fn stage(&self, bytes: &[u8]) -> Result<BlobTreeEntryV1, BlobError> {
        stage_chunk(self.begin_edit()?, bytes)
    }
}

impl DirectoryBlobWriteSession<'_> {
    pub fn write_chunk(&mut self, bytes: &[u8]) -> Result<(), BlobError> {
        let store = self.store;
        let chunks = &mut self.chunks;
        self.buffer.write_chunk(bytes, &mut |bytes| {
            store.stage(bytes).map(|entry| chunks.push(entry))
        })
    }

    pub fn copy_from_reader<R: Read>(&mut self, reader: &mut R) -> Result<u64, BlobError> {
        let store = self.store;
        let chunks = &mut self.chunks;
        self.buffer.copy_from_reader(reader, &mut |bytes| {
            store.stage(bytes).map(|entry| chunks.push(entry))
        })
    }

    pub fn commit(mut self) -> Result<BlobHead, BlobError> {
        let content = self
            .buffer
            .finish(&mut |bytes| self.store.stage(bytes).map(|entry| self.chunks.push(entry)))?;
        commit_object(
            self.store,
            self.namespace,
            self.key,
            self.options,
            content,
            self.chunks,
        )
    }

    pub fn abort(self) -> Result<(), BlobError> {
        drop(self);
        Ok(())
    }
}

fn commit_object(
    store: DirectoryBlobStore<'_>,
    namespace: BlobNamespace,
    key: BlobKey,
    options: BlobPutOptions,
    content: CompletedBlobContent,
    chunks: Vec<BlobTreeEntryV1>,
) -> Result<BlobHead, BlobError> {
    let mut commit = store.begin_edit()?;
    let reader = commit.reader()?;
    let mut roots = NamedCatalogRoots::load(&reader)?;
    let address = CatalogKey::object(&namespace, &key);
    let current = selected_manifest(&reader, roots.objects, address.as_bytes())?;
    options
        .precondition
        .check(current.as_ref().map(|(_, manifest)| manifest.head.etag))?;
    let head = BlobHead {
        namespace,
        key,
        etag: content.etag,
        byte_len: content.byte_len,
        chunk_count: content.chunk_count,
        chunk_size: CHUNK_BYTES as u32,
        content_type: options.content_type,
        metadata: options.metadata,
        created_generation: commit.next_generation()?,
    };
    let mut deltas = ReferenceChanges::default();
    let mut replaced = Vec::new();
    if let Some((record, manifest)) = current {
        deltas.remove_manifest(&reader, record, manifest, &mut replaced)?;
    }
    for &entry in &chunks {
        deltas.add(entry, 1)?;
    }
    drop(reader);
    let tree = build_tree(&mut commit, chunks)?;
    let manifest = NamedBlobManifest { head, tree };
    let record = commit.stage(&manifest.encode(address.as_bytes())?)?;
    NamedIndex::Objects.insert(
        &mut commit,
        &mut roots.objects,
        &mut replaced,
        address.into_bytes(),
        encode_locator(Some(record)).to_vec(),
    )?;
    deltas.apply(&mut commit, &mut roots, &mut replaced)?;
    commit.publish(roots, replaced)?;
    Ok(manifest.head)
}

#[derive(Default)]
pub(super) struct ReferenceChanges(BTreeMap<[u8; 32], (PersistedRecordIdentity, i64)>);

impl ReferenceChanges {
    fn add(&mut self, entry: BlobTreeEntryV1, delta: i64) -> Result<(), BlobError> {
        let change = self.0.entry(entry.digest()).or_insert((entry.record(), 0));
        if change.0 != entry.record() {
            return Err(BlobError::StorageUnavailable);
        }
        change.1 = change
            .1
            .checked_add(delta)
            .ok_or(BlobError::StorageUnavailable)?;
        Ok(())
    }

    pub(super) fn remove_manifest(
        &mut self,
        reader: &PhysicalRecordReader,
        record: PersistedRecordIdentity,
        manifest: NamedBlobManifest,
        replaced: &mut Vec<PersistedRecordIdentity>,
    ) -> Result<(), BlobError> {
        replaced.push(record);
        if let Some(root) = manifest.tree {
            visit_chunks(
                reader,
                root,
                manifest.head.byte_len,
                replaced,
                &mut |entry| self.add(entry, -1),
            )?;
        }
        Ok(())
    }

    pub(super) fn apply(
        self,
        commit: &mut CatalogCommit<'_>,
        roots: &mut NamedCatalogRoots,
        replaced: &mut Vec<PersistedRecordIdentity>,
    ) -> Result<(), BlobError> {
        let reader = commit.reader()?;
        let mut edits = Vec::new();
        for (digest, (record, delta)) in self.0 {
            if delta == 0 {
                continue;
            }
            let mut chunk = ChunkCustody::find(&reader, roots.chunks, &digest)?
                .ok_or(BlobError::StorageUnavailable)?;
            if chunk.record != record {
                return Err(BlobError::StorageUnavailable);
            }
            chunk.references = chunk
                .references
                .checked_add_signed(delta)
                .ok_or(BlobError::StorageUnavailable)?;
            edits.push(ExistingCellEdit {
                key: digest.to_vec(),
                value: Some(chunk.encode()),
            });
        }
        drop(reader);
        NamedIndex::Chunks.edit_existing(commit, &mut roots.chunks, replaced, &edits)
    }
}
