//! Reading blobs: object records and chunks, verified as they load.
//!
//! A reader looks a frame up under the blob state lock and reads it
//! without the lock. A frame that fails to read or verify is read again
//! under the lock, where no compaction can move it: a chunk that still
//! fails is quarantined (its frame copied aside, its entry dropped, so a
//! later write of the same bytes heals it) and refused.

use worth_id::usize_to_u64;

use crate::blob::object::ObjectRecord;
use crate::blob::segment::{chunk_bytes, object_record, segment_name, Location};
use crate::blob::{hex, BlobId, BlobReader, BlobStore, ChunkId, QUARANTINE_DIR};
use crate::Error;

/// What re-reading a chunk under the lock found.
pub(crate) enum Confirmed {
    /// Its frame verifies after all (a compaction had moved it).
    Sound(Vec<u8>),
    /// Its frame still fails: copied aside and dropped from the index.
    Quarantined,
    /// Collection or another reader dropped it meanwhile.
    Gone,
}

impl BlobStore {
    /// Whether the blob is stored.
    pub fn contains(&self, blob: BlobId) -> Result<bool, Error> {
        Ok(self.inner.state()?.index.objects.contains_key(&blob))
    }

    /// A seekable reader over the blob.
    pub fn reader(&self, blob: BlobId) -> Result<BlobReader, Error> {
        let record = self.object(blob)?;
        Ok(BlobReader::new(self.clone(), record.len, record.chunks))
    }

    /// The whole blob.
    pub fn read_all(&self, blob: BlobId) -> Result<Vec<u8>, Error> {
        let record = self.object(blob)?;
        // The recorded length only sizes the buffer up front.
        let mut bytes = Vec::with_capacity(usize::try_from(record.len).unwrap_or(0));
        for chunk in &record.chunks {
            bytes.extend_from_slice(&self.read_chunk(chunk)?);
        }
        Ok(bytes)
    }

    pub(crate) fn frame(&self, at: Location) -> Result<Vec<u8>, Error> {
        let len = usize::try_from(at.len).map_err(|_| Error::TooLarge {
            bytes: at.len,
            limit: usize_to_u64(usize::MAX),
        })?;
        self.inner
            .media
            .read_range(&segment_name(at.segment), at.offset, len)
    }

    pub(crate) fn object(&self, blob: BlobId) -> Result<ObjectRecord, Error> {
        let missing = || Error::BlobMissing {
            blob: blob.to_string(),
        };
        let at = self.inner.state()?.index.objects.get(&blob).map(|e| e.at);
        let read = at.ok_or_else(missing).map(|at| self.frame(at));
        if let Ok(Ok(frame)) = &read
            && let Some(record) = object_record(frame, blob)
        {
            return Ok(record);
        }
        // Again under the lock: a compaction may have moved the record.
        let state = self.inner.state()?;
        let at = state.index.objects.get(&blob).ok_or_else(missing)?.at;
        self.object_at(blob, at)
    }

    /// The object record at `at`, read under the blob state lock.
    pub(crate) fn object_at(&self, blob: BlobId, at: Location) -> Result<ObjectRecord, Error> {
        object_record(&self.frame(at)?, blob).ok_or_else(|| {
            Error::corrupt(
                &format!("blob {blob}"),
                0,
                "its object record fails its checksum",
            )
        })
    }

    /// A chunk's bytes; a chunk whose frame no longer verifies is
    /// quarantined and refused.
    pub(crate) fn read_chunk(&self, chunk: &ChunkId) -> Result<Vec<u8>, Error> {
        let at = self.inner.state()?.index.chunks.get(chunk).copied();
        let Some(at) = at else {
            return Err(Error::ChunkCorrupt { chunk: hex(chunk) });
        };
        if let Ok(frame) = self.frame(at)
            && let Some(bytes) = chunk_bytes(&frame, chunk)
        {
            return Ok(bytes);
        }
        match self.confirm_corrupt(chunk)? {
            Confirmed::Sound(bytes) => Ok(bytes),
            Confirmed::Quarantined | Confirmed::Gone => {
                Err(Error::ChunkCorrupt { chunk: hex(chunk) })
            }
        }
    }

    /// Re-reads a chunk that failed to load under the blob state lock,
    /// quarantining it if its frame still fails to verify. A read the
    /// media refuses is reported, never taken for corruption.
    pub(crate) fn confirm_corrupt(&self, chunk: &ChunkId) -> Result<Confirmed, Error> {
        let mut state = self.inner.state()?;
        let Some(at) = state.index.chunks.get(chunk).copied() else {
            return Ok(Confirmed::Gone);
        };
        let frame = self.frame(at)?;
        if let Some(bytes) = chunk_bytes(&frame, chunk) {
            return Ok(Confirmed::Sound(bytes));
        }
        self.inner
            .media
            .atomic_replace(&format!("{QUARANTINE_DIR}/{}", hex(chunk)), &frame)?;
        state.index.remove_chunk(chunk);
        Ok(Confirmed::Quarantined)
    }
}
