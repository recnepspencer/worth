//! Reading blobs: object records and chunks, verified as they load.
//!
//! A reader looks a frame up under the blob state lock and reads it
//! without the lock. A frame that fails to read or verify is read again
//! under the lock, where no compaction can move it: a chunk that still
//! fails is quarantined (its frame copied aside, its entry dropped, so a
//! later write of the same bytes heals it) and refused.

use std::sync::MutexGuard;

use worth_id::usize_to_u64;

use crate::blob::index::BlobIndex;
use crate::blob::object::ObjectRecord;
use crate::blob::segment::{segment_name, verified_chunk, verified_object, Location};
use crate::blob::store::BlobsState;
use crate::blob::{hex, BlobId, BlobReader, BlobStore, ChunkId, QUARANTINE_DIR};
use crate::Error;

/// What reading a frame the index names found.
pub(super) enum Checked<'a, T> {
    /// It verifies.
    Sound(T),
    /// The index no longer names it.
    Gone,
    /// It still fails to verify under the blob state lock, which stays
    /// held: nothing can move or drop the frame until the caller is done.
    Unsound {
        frame: Vec<u8>,
        state: MutexGuard<'a, BlobsState>,
    },
}

impl BlobStore {
    /// Whether the blob is stored (for an overlay: in it or under it).
    pub fn contains(&self, blob: BlobId) -> Result<bool, Error> {
        match self.beneath(blob)? {
            Some(under) => under.contains(blob),
            None => {
                let state = self.inner.state()?;
                Ok(state.overlay.as_ref().map_or_else(
                    || state.index.object(&blob).is_some(),
                    |m| m.contains(&blob),
                ))
            }
        }
    }

    /// A seekable reader over the blob.
    pub fn reader(&self, blob: BlobId) -> Result<BlobReader, Error> {
        self.reader_quarantining(blob, true)
    }

    /// An overlay reads its store through and never writes to it: a chunk
    /// beneath it that fails to verify is refused, never quarantined.
    pub(super) fn reader_quarantining(
        &self,
        blob: BlobId,
        quarantine: bool,
    ) -> Result<BlobReader, Error> {
        if let Some(under) = self.beneath(blob)? {
            return under.reader_quarantining(blob, false);
        }
        let pin = self.pin(&mut *self.inner.state()?, blob);
        let record = self.object(blob)?;
        Ok(BlobReader::new(pin, record.len, record.chunks, quarantine))
    }

    /// The whole blob.
    pub fn read_all(&self, blob: BlobId) -> Result<Vec<u8>, Error> {
        self.read_bytes(blob, true)
    }

    /// The store an overlay reads `blob` from when it holds none itself.
    pub(super) fn beneath(&self, blob: BlobId) -> Result<Option<&BlobStore>, Error> {
        let Some(under) = &self.inner.under else {
            return Ok(None);
        };
        let state = self.inner.state()?;
        let held = state.overlay.as_ref().map_or_else(
            || state.index.object(&blob).is_some(),
            |m| m.contains(&blob),
        );
        Ok((!held).then_some(under))
    }

    /// Admission must report damaged chunks without quarantining them, and
    /// an overlay reads its store through without quarantining either.
    pub(crate) fn read_bytes(&self, blob: BlobId, quarantine: bool) -> Result<Vec<u8>, Error> {
        if let Some(under) = self.beneath(blob)? {
            return under.read_bytes(blob, false);
        }
        if let Some(bytes) = self
            .inner
            .state()?
            .overlay
            .as_ref()
            .and_then(|m| m.read_all(&blob))
        {
            return Ok(bytes);
        }
        let _pin = self.pin(&mut *self.inner.state()?, blob);
        let record = self.object(blob)?;
        // The recorded length only sizes the buffer up front.
        let mut bytes = Vec::with_capacity(usize::try_from(record.len).unwrap_or(0));
        for chunk in &record.chunks {
            bytes.extend_from_slice(&self.checked_chunk(chunk, quarantine)?);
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

    /// Reads the frame `locate` finds in the index and checks it with
    /// `verify`: first without the blob state lock, then, when that read
    /// fails or does not verify, again under it, where no compaction can
    /// move the frame. A read the media refuses under the lock is
    /// reported, never taken for a frame that fails to verify.
    pub(super) fn read_verified<T>(
        &self,
        locate: impl Fn(&BlobIndex) -> Option<Location>,
        verify: impl Fn(&[u8]) -> Option<T>,
    ) -> Result<Checked<'_, T>, Error> {
        let first = locate(&self.inner.state()?.index);
        if let Some(at) = first
            && let Ok(frame) = self.frame(at)
            && let Some(value) = verify(&frame)
        {
            return Ok(Checked::Sound(value));
        }
        let state = self.inner.state()?;
        let Some(at) = locate(&state.index) else {
            return Ok(Checked::Gone);
        };
        let frame = self.frame(at)?;
        Ok(match verify(&frame) {
            Some(value) => Checked::Sound(value),
            None => Checked::Unsound { frame, state },
        })
    }

    /// Logical object lookups, independent of chunk count or media retries.
    pub fn object_reads(&self) -> u64 {
        self.inner
            .object_reads
            .load(std::sync::atomic::Ordering::Relaxed)
    }

    pub(crate) fn object(&self, blob: BlobId) -> Result<ObjectRecord, Error> {
        self.inner
            .object_reads
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        if let Some(record) = self
            .inner
            .state()?
            .overlay
            .as_ref()
            .and_then(|m| m.object(&blob))
        {
            return Ok(record);
        }
        let locate = |index: &BlobIndex| index.object(&blob).map(|entry| entry.at);
        match self.read_verified(locate, |frame| verified_object(frame, blob))? {
            Checked::Sound(record) => Ok(record),
            Checked::Gone => Err(Error::BlobMissing {
                blob: blob.to_string(),
            }),
            Checked::Unsound { .. } => Err(unsound_object(blob)),
        }
    }

    /// The object record at `at`, read under the blob state lock.
    pub(super) fn object_at(&self, blob: BlobId, at: Location) -> Result<ObjectRecord, Error> {
        verified_object(&self.frame(at)?, blob).ok_or_else(|| unsound_object(blob))
    }

    /// A chunk's bytes; a chunk whose frame no longer verifies is
    /// quarantined and refused.
    pub(crate) fn read_chunk(&self, chunk: &ChunkId) -> Result<Vec<u8>, Error> {
        self.checked_chunk(chunk, true)
    }

    pub(super) fn checked_chunk(
        &self,
        chunk: &ChunkId,
        quarantine: bool,
    ) -> Result<Vec<u8>, Error> {
        if let Some(bytes) = self
            .inner
            .state()?
            .overlay
            .as_ref()
            .and_then(|m| m.chunk(chunk))
        {
            return Ok(bytes.to_vec());
        }
        let locate = |index: &BlobIndex| index.chunk(chunk);
        match self.read_verified(locate, |frame| verified_chunk(frame, chunk))? {
            Checked::Sound(bytes) => Ok(bytes),
            Checked::Gone => Err(Error::ChunkCorrupt { chunk: hex(chunk) }),
            Checked::Unsound { frame, mut state } => {
                if quarantine {
                    self.quarantine(&mut state, chunk, &frame)?;
                }
                Err(Error::ChunkCorrupt { chunk: hex(chunk) })
            }
        }
    }

    /// Copies a chunk's frame that fails to verify aside and drops its
    /// entry, so a later write of the same bytes heals it.
    pub(super) fn quarantine(
        &self,
        state: &mut BlobsState,
        chunk: &ChunkId,
        frame: &[u8],
    ) -> Result<(), Error> {
        self.inner
            .media
            .atomic_replace(&format!("{QUARANTINE_DIR}/{}", hex(chunk)), frame)?;
        state.index.remove_chunk(chunk);
        state.index.touched();
        Ok(())
    }
}

fn unsound_object(blob: BlobId) -> Error {
    Error::corrupt(
        &format!("blob {blob}"),
        0,
        "its object record fails its checksum",
    )
}
