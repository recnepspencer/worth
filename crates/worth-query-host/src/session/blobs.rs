//! Blob uploads and reads. An upload streams into a staged lease, so a
//! crashed or abandoned upload is resumed or aborted by its lease, and a
//! committed upload answers the [`BlobRef`] a row stores.

use sha2::{Digest, Sha256};
use worth_store::{BlobId, BlobReader, BlobWriter, LeaseId};
use worth_value::BlobRef;

use super::Session;
use crate::Error;

/// The session's blob plane.
pub struct SessionBlobs<'s, P> {
    session: &'s Session<P>,
}

/// One upload in progress.
pub struct BlobUpload {
    writer: BlobWriter,
    content: Sha256,
}

impl<'s, P> SessionBlobs<'s, P> {
    pub(super) fn new(session: &'s Session<P>) -> Self {
        Self { session }
    }

    /// Starts an upload under a fresh staging lease.
    pub fn writer(&self) -> Result<BlobUpload, Error> {
        let writer = self.session.core.rel.stage_blob()?;
        Ok(BlobUpload {
            writer,
            content: Sha256::new(),
        })
    }

    /// Resumes the staged upload of `lease` after a restart. Only its
    /// durable prefix survived: [`BlobUpload::len`] bytes, which `pushed`
    /// (every byte pushed before) must start with; push the rest from
    /// there.
    pub fn resume(&self, lease: LeaseId, pushed: &[u8]) -> Result<BlobUpload, Error> {
        self.session.core.admit()?;
        let writer = self.session.core.rel.store().blobs().resume(lease)?;
        let durable = usize::try_from(writer.len())
            .map_err(|_| Error::unsupported("blob", "the durable prefix exceeds memory"))?;
        let prefix = pushed.get(..durable).ok_or(Error::unsupported(
            "blob",
            "resume needs every byte of the durable prefix",
        ))?;
        let mut content = Sha256::new();
        content.update(prefix);
        Ok(BlobUpload { writer, content })
    }

    /// Aborts the staged upload of `lease`, releasing its chunks.
    pub fn abort_staged(&self, lease: LeaseId) -> Result<(), Error> {
        Ok(self.session.core.rel.store().blobs().abort_staged(lease)?)
    }

    /// Reads committed blob `blob` (`Read + Seek`).
    pub fn open(&self, blob: &BlobRef) -> Result<BlobReader, Error> {
        self.session.core.admit()?;
        Ok(self
            .session
            .core
            .rel
            .store()
            .blobs()
            .reader(BlobId::from_bytes(blob.chunk_root()))?)
    }
}

impl BlobUpload {
    /// The staging lease that resumes or aborts this upload.
    pub fn lease(&self) -> LeaseId {
        self.writer.lease()
    }

    /// Bytes pushed so far.
    pub fn len(&self) -> u64 {
        self.writer.len()
    }

    pub fn is_empty(&self) -> bool {
        self.writer.is_empty()
    }

    pub fn push(&mut self, bytes: &[u8]) -> Result<(), Error> {
        self.content.update(bytes);
        Ok(self.writer.push(bytes)?)
    }

    /// Seals the upload: the reference a row stores.
    pub fn commit(self) -> Result<BlobRef, Error> {
        let length = self.writer.len();
        let id = self.writer.commit()?;
        Ok(BlobRef::new(
            self.content.finalize().into(),
            id.to_bytes(),
            length,
        ))
    }

    /// Abandons the upload and releases its chunks.
    pub fn abort(self) -> Result<(), Error> {
        Ok(self.writer.abort()?)
    }
}
