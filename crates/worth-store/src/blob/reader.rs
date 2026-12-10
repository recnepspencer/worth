//! `BlobReader`: seekable reads that verify every chunk.

use std::io::{self, Read, Seek, SeekFrom};

use worth_id::usize_to_u64;

use crate::blob::{BlobStore, ChunkId, CHUNK_BYTES};
use crate::Error;

/// Reads a blob chunk by chunk, verifying each chunk's hash as it loads.
pub struct BlobReader {
    store: BlobStore,
    len: u64,
    chunks: Vec<ChunkId>,
    position: u64,
    loaded: Option<(usize, Vec<u8>)>,
}

impl BlobReader {
    pub(crate) fn new(store: BlobStore, len: u64, chunks: Vec<ChunkId>) -> Self {
        Self {
            store,
            len,
            chunks,
            position: 0,
            loaded: None,
        }
    }

    /// The blob's length in bytes.
    pub fn len(&self) -> u64 {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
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
            slot => &slot.insert((index, self.store.read_chunk(id)?)).1,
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
