//! `BlobWriter`: one resumable upload.

use std::io;

use sha2::{Digest, Sha256};
use worth_id::usize_to_u64;

use crate::blob::lease::{lease_name, LeaseRecord};
use crate::blob::object::ObjectRecord;
use crate::blob::{
    fanout_name, sha256, BlobId, BlobStore, LeaseId, CHUNKS_DIR, CHUNK_BYTES, OBJECTS_DIR,
};
use crate::Error;

/// Streams a blob into the store under a staging lease.
///
/// Each whole 64 KiB chunk is stored durably and recorded in the lease as
/// soon as it fills, so a crash loses at most the unfinished chunk:
/// [`BlobStore::resume`] continues from [`BlobWriter::durable_len`].
pub struct BlobWriter {
    store: BlobStore,
    lease: LeaseId,
    buffer: Vec<u8>,
    chunks: Vec<[u8; 32]>,
    durable_len: u64,
    hasher: Sha256,
    closed: bool,
}

impl BlobWriter {
    pub(crate) fn start(store: BlobStore, lease: LeaseId) -> Self {
        Self {
            store,
            lease,
            buffer: Vec::with_capacity(CHUNK_BYTES),
            chunks: Vec::new(),
            durable_len: 0,
            hasher: Sha256::new(),
            closed: false,
        }
    }

    pub(crate) fn resume(
        store: BlobStore,
        lease: LeaseId,
        record: LeaseRecord,
        chunks: Vec<Vec<u8>>,
    ) -> Self {
        let mut writer = Self::start(store, lease);
        for chunk in &chunks {
            writer.hasher.update(chunk);
        }
        writer.chunks = record.chunks;
        writer.durable_len = record.len;
        writer
    }

    pub fn lease(&self) -> LeaseId {
        self.lease
    }

    /// Bytes accepted so far.
    pub fn len(&self) -> u64 {
        self.durable_len + usize_to_u64(self.buffer.len())
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Bytes stored durably: where a resumed upload continues.
    pub fn durable_len(&self) -> u64 {
        self.durable_len
    }

    /// Appends `bytes`, storing every chunk that fills.
    pub fn push(&mut self, mut bytes: &[u8]) -> Result<(), Error> {
        while !bytes.is_empty() {
            let room = CHUNK_BYTES - self.buffer.len();
            let (fits, rest) = bytes.split_at_checked(room).unwrap_or((bytes, &[]));
            self.buffer.extend_from_slice(fits);
            bytes = rest;
            if self.buffer.len() == CHUNK_BYTES {
                self.store_chunk()?;
            }
        }
        Ok(())
    }

    /// Registers the chunk with the lease (so collection treats it as an
    /// obligation), stores it if no identical chunk is stored, then records
    /// it durably in the lease.
    fn store_chunk(&mut self) -> Result<(), Error> {
        let chunk = std::mem::take(&mut self.buffer);
        let id = sha256(&chunk);
        let inner = &self.store.inner;
        {
            let mut state = inner.state();
            let open = state
                .leases
                .get_mut(&self.lease)
                .ok_or(Error::LeaseMissing {
                    lease: self.lease.get(),
                })?;
            open.pending.push(id);
        }
        let name = fanout_name(CHUNKS_DIR, &id);
        if inner.media.stat(&name)? != Some(usize_to_u64(chunk.len())) {
            inner.media.atomic_replace(&name, &chunk)?;
        }
        let mut chunks = self.chunks.clone();
        chunks.push(id);
        let record = LeaseRecord {
            lease: self.lease,
            created_epoch: inner.epoch,
            chunks,
            len: self.durable_len + usize_to_u64(chunk.len()),
        };
        // The lease record is rewritten only while the lease is still open
        // (under the lock an abort takes), so an aborted lease never
        // reappears on the media.
        let mut state = inner.state();
        let open = state
            .leases
            .get_mut(&self.lease)
            .ok_or(Error::LeaseMissing {
                lease: self.lease.get(),
            })?;
        inner
            .media
            .atomic_replace(&lease_name(self.lease), &record.encode()?)?;
        open.pending.retain(|pending| *pending != id);
        self.hasher.update(&chunk);
        self.chunks.clone_from(&record.chunks);
        self.durable_len = record.len;
        open.record = record;
        self.buffer = Vec::with_capacity(CHUNK_BYTES);
        Ok(())
    }

    /// Stores the last chunk and the object record, then closes the lease.
    ///
    /// Refuses a lease aborted meanwhile. The blob state stays locked from
    /// that check until the lease is gone, so no abort, collection pass or
    /// checkpoint interleaves: collection sees either the open lease (whose
    /// chunks it must keep) or the young blob that now holds them.
    pub fn commit(mut self) -> Result<BlobId, Error> {
        if !self.buffer.is_empty() {
            self.store_chunk()?;
        }
        let blob = BlobId::from_bytes(self.hasher.clone().finalize().into());
        let inner = &self.store.inner;
        let mut state = inner.state();
        if !state.leases.contains_key(&self.lease) {
            return Err(Error::LeaseMissing {
                lease: self.lease.get(),
            });
        }
        let name = fanout_name(OBJECTS_DIR, &blob.to_bytes());
        if inner.media.stat(&name)?.is_none() {
            let record = ObjectRecord {
                len: self.durable_len,
                chunks: self.chunks.clone(),
            };
            inner.media.atomic_replace(&name, &record.encode()?)?;
        }
        state.young.insert(blob);
        state.leases.remove(&self.lease);
        inner.media.remove(&lease_name(self.lease))?;
        self.closed = true;
        Ok(blob)
    }

    /// Abandons the upload: drops its lease, never its chunks.
    pub fn abort(mut self) -> Result<(), Error> {
        self.closed = true;
        self.store.abort_staged(self.lease)
    }
}

impl io::Write for BlobWriter {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.push(bytes)?;
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Drop for BlobWriter {
    fn drop(&mut self) {
        if !self.closed
            && let Some(open) = self.store.inner.state().leases.get_mut(&self.lease)
        {
            open.attached = false;
            open.pending.clear();
        }
    }
}
