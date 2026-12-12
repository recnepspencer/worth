//! `BlobReader`: seekable reads that verify every chunk.

use std::io::{self, Read, Seek, SeekFrom};

use worth_id::usize_to_u64;

use crate::blob::{BlobId, BlobStore, ChunkId, CHUNK_BYTES};
use crate::Error;

/// A hold on a stored object and all its chunks. The index and pins
/// change under one mutex, including when a writer first publishes it.
pub struct BlobPin {
    store: BlobStore,
    blob: BlobId,
    archive: bool,
}

impl BlobPin {
    pub(crate) fn read_chunk(&self, id: &ChunkId, len: u64) -> Result<Vec<u8>, Error> {
        let bytes = self.store.read_chunk(id)?;
        if usize_to_u64(bytes.len()) != len || len == 0 {
            return Err(Error::corrupt("blob object", 0, "chunk length"));
        }
        Ok(bytes)
    }

    pub fn id(&self) -> BlobId {
        self.blob
    }
}

impl BlobStore {
    pub(crate) fn verify_object(&self, id: BlobId) -> Result<(), Error> {
        use sha2::{Digest, Sha256};
        let mut hash = Sha256::new();
        self.reader(id)?.visit_chunks(|chunk| {
            hash.update(chunk);
            Ok(())
        })?;
        if <[u8; 32]>::from(hash.finalize()) != id.to_bytes() {
            return Err(Error::ArchiveDiverged);
        }
        Ok(())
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
                *self.inner.state()?.archive_pins.entry(id).or_default() += 1;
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
}

impl BlobReader {
    pub(crate) fn new(pin: BlobPin, len: u64, chunks: Vec<ChunkId>) -> Self {
        Self {
            pin,
            len,
            chunks,
            position: 0,
            loaded: None,
        }
    }

    /// Retain the object through publication without retaining the chunk list.
    pub fn into_pin(self) -> BlobPin {
        self.pin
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

    pub fn visit_chunks(
        &self,
        mut visit: impl FnMut(&[u8]) -> Result<(), Error>,
    ) -> Result<(), Error> {
        self.visit_ids(|id, len| visit(&self.pin.read_chunk(id, len)?))
    }

    /// Two archive parts may be supplied by different stores. Deduplicating
    /// the destination must not hide damage to a second physical source.
    pub(crate) fn verify_other_source(
        &self,
        first: &BlobPin,
        id: &ChunkId,
        len: u64,
    ) -> Result<(), Error> {
        if !std::sync::Arc::ptr_eq(&first.store.inner, &self.pin.store.inner) {
            self.pin.read_chunk(id, len)?;
        }
        Ok(())
    }

    pub(crate) fn visit_ids(
        &self,
        mut visit: impl FnMut(&ChunkId, u64) -> Result<(), Error>,
    ) -> Result<(), Error> {
        let mut left = self.len;
        for id in &self.chunks {
            let len = left.min(usize_to_u64(CHUNK_BYTES));
            if len == 0 {
                return Err(Error::corrupt("blob object", self.len, "chunk length"));
            }
            visit(id, len)?;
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

impl Read for BlobReader {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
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
            )
            .into());
        };
        let chunk: &[u8] = match &mut self.loaded {
            Some((loaded, bytes)) if *loaded == index => bytes,
            slot => &slot.insert((index, self.pin.store.read_chunk(id)?)).1,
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
            )
            .into());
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
