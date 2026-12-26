//! `BlobReader`: seekable reads that verify every chunk.

use std::io::{self, Read, Seek, SeekFrom};

use worth_id::usize_to_u64;

use crate::blob::{BlobId, BlobStore, ChunkId, CHUNK_BYTES};
use crate::Error;

/// Read-only view onto a [`BlobStore`]: exposes content reads and outbound
/// verified copies without any upload, staging, ingestion, or mutation power.
#[derive(Clone)]
pub struct BlobReadView {
    store: BlobStore,
}

impl BlobReadView {
    pub(crate) fn new(store: BlobStore) -> Self {
        Self { store }
    }

    pub fn read_all(&self, id: BlobId) -> Result<Vec<u8>, Error> {
        self.store.read_bytes(id, false)
    }

    pub fn reader(&self, id: BlobId) -> Result<BlobReader, Error> {
        self.store.reader_quarantining(id, false)
    }

    pub fn contains(&self, id: BlobId) -> Result<bool, Error> {
        self.store.contains(id)
    }

    /// Copies `ids` out of this read-only view into a writable destination store
    /// without quarantining corrupt source chunks.
    pub fn copy_blobs(
        &self,
        ids: impl IntoIterator<Item = BlobId>,
        to: &BlobStore,
    ) -> Result<(), Error> {
        self.store.copy_verified(to, ids, false).map(drop)
    }
}

/// A hold on a stored object and all its chunks. The index and pins
/// change under one mutex, including when a writer first publishes it.
pub struct BlobPin {
    store: BlobStore,
    blob: BlobId,
    archive: bool,
}

impl BlobPin {
    pub fn id(&self) -> BlobId {
        self.blob
    }
}

impl BlobStore {
    /// Read-only view onto this blob store (no upload, staging, or ingest power).
    pub fn read_view(&self) -> BlobReadView {
        BlobReadView::new(self.clone())
    }

    /// The whole object holds: [`BlobReader::verify_whole`].
    pub(crate) fn verify_object(&self, id: BlobId) -> Result<(), Error> {
        self.reader(id)?.verify_whole()
    }

    /// Acquire before WAL assignment. The pin and the length come from
    /// the same object, including for uploads older than the base.
    pub(crate) fn pin_charges(
        &self,
        charges: &crate::BlobCharges,
    ) -> Result<crate::PinnedBlobs, Error> {
        charges
            .iter()
            .map(|(&id, &length)| {
                {
                    let mut state = self.inner.state()?;
                    state.spare(id);
                    *state.archive_pins.entry(id).or_default() += 1;
                }
                let pin = BlobPin {
                    store: self.clone(),
                    blob: id,
                    archive: true,
                };
                if self.object(id)?.len != length {
                    return Err(Error::ArchiveDiverged);
                }
                Ok((id, (length, pin)))
            })
            .collect()
    }

    pub(super) fn pin(&self, state: &mut super::store::BlobsState, blob: BlobId) -> BlobPin {
        state.spare(blob);
        *state.pins.entry(blob).or_default() += 1;
        BlobPin {
            store: self.clone(),
            blob,
            archive: false,
        }
    }
}

impl Drop for BlobPin {
    fn drop(&mut self) {
        let mut state = self.store.inner.state_unchecked();
        let pins = if self.archive {
            &mut state.archive_pins
        } else {
            &mut state.pins
        };
        if let Some(count) = pins.get_mut(&self.blob) {
            *count -= 1;
            if *count == 0 {
                pins.remove(&self.blob);
            }
        }
    }
}

/// Reads a blob chunk by chunk, verifying each chunk's hash as it loads.
pub struct BlobReader {
    pin: BlobPin,
    len: u64,
    chunks: Vec<ChunkId>,
    position: u64,
    loaded: Option<(usize, Vec<u8>)>,
    /// Whether a chunk that fails to verify is quarantined: never when an
    /// overlay reads its store through.
    quarantine: bool,
}

impl BlobReader {
    pub(crate) fn new(pin: BlobPin, len: u64, chunks: Vec<ChunkId>, quarantine: bool) -> Self {
        Self {
            pin,
            len,
            chunks,
            position: 0,
            loaded: None,
            quarantine,
        }
    }

    /// Retain the object through publication without retaining the chunk list.
    pub fn into_pin(self) -> BlobPin {
        self.pin
    }

    /// Retain the object pin along with its decoded chunk list for durability checks.
    pub(super) fn into_pin_and_chunks(self) -> (BlobPin, Vec<ChunkId>) {
        (self.pin, self.chunks)
    }

    /// SHA-256 of the complete representation held by this reader's pin.
    pub fn content_digest(&self) -> [u8; 32] {
        self.pin.id().to_bytes()
    }

    /// The blob's length in bytes.
    pub fn len(&self) -> u64 {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// The one whole-object check: every chunk verifies, the chunks tile
    /// the recorded length, and together they hash to the blob's id.
    /// Damage is [`Error::ChunkCorrupt`], [`Error::Corrupt`] (a chunk
    /// length) or [`Error::ArchiveDiverged`] (the whole-blob digest).
    pub(crate) fn verify_whole(&self) -> Result<(), Error> {
        use sha2::{Digest, Sha256};
        let mut hash = Sha256::new();
        self.visit_chunks(|chunk| {
            hash.update(chunk);
            Ok(())
        })?;
        if <[u8; 32]>::from(hash.finalize()) != self.content_digest() {
            return Err(Error::ArchiveDiverged);
        }
        Ok(())
    }

    pub fn visit_chunks(
        &self,
        mut visit: impl FnMut(&[u8]) -> Result<(), Error>,
    ) -> Result<(), Error> {
        let mut left = self.len;
        for id in &self.chunks {
            let chunk = self.pin.store.checked_chunk(id, self.quarantine)?;
            let len = usize_to_u64(chunk.len());
            if len == 0 || len != left.min(usize_to_u64(CHUNK_BYTES)) {
                return Err(Error::corrupt(
                    "blob object",
                    self.len - left,
                    "chunk length",
                ));
            }
            visit(&chunk)?;
            left -= len;
        }
        if left != 0 {
            return Err(Error::corrupt(
                "blob object",
                self.len - left,
                "missing chunk",
            ));
        }
        Ok(())
    }
}

impl BlobReader {
    /// Reads the next bytes like [`Read::read`], refusing with the store's
    /// own error instead of its `io::Error` form.
    pub fn read_some(&mut self, out: &mut [u8]) -> Result<usize, Error> {
        if self.position >= self.len || out.is_empty() {
            return Ok(0);
        }
        let chunk_bytes = usize_to_u64(CHUNK_BYTES);
        let Some((index, id)) = usize::try_from(self.position / chunk_bytes)
            .ok()
            .and_then(|index| Some((index, self.chunks.get(index)?)))
        else {
            return Err(Error::corrupt(
                "blob object",
                self.position,
                "the object's length runs past its chunk list",
            ));
        };
        let chunk: &[u8] = match &mut self.loaded {
            Some((loaded, bytes)) if *loaded == index => bytes,
            slot => {
                &slot
                    .insert((index, self.pin.store.checked_chunk(id, self.quarantine)?))
                    .1
            }
        };
        // The remainder modulo `CHUNK_BYTES` always fits `usize`.
        let within = usize::try_from(self.position % chunk_bytes).unwrap_or(usize::MAX);
        // The position is short of the object's length, so its chunk holds
        // at least one byte past `within`; a shorter chunk is a corrupt
        // object, never the end of the blob.
        let Some(source) = chunk.get(within..).filter(|rest| !rest.is_empty()) else {
            return Err(Error::corrupt(
                "blob object",
                self.position,
                "a chunk ends before the object's length",
            ));
        };
        let count = source.len().min(out.len());
        // `count` is at most either length, so both ranges exist.
        if let (Some(target), Some(source)) = (out.get_mut(..count), source.get(..count)) {
            target.copy_from_slice(source);
        }
        self.position += usize_to_u64(count);
        Ok(count)
    }
}

impl Read for BlobReader {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        Ok(self.read_some(out)?)
    }
}

impl Seek for BlobReader {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let target = match to {
            SeekFrom::Start(offset) => Some(offset),
            SeekFrom::End(delta) => self.len.checked_add_signed(delta),
            SeekFrom::Current(delta) => self.position.checked_add_signed(delta),
        };
        self.position = target.ok_or(Error::SeekBeforeStart)?;
        Ok(self.position)
    }
}
