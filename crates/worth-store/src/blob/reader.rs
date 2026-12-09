//! `BlobReader`: seekable reads that verify every chunk.

use std::io::{self, Read, Seek, SeekFrom};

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
        let index = (self.position / CHUNK_BYTES as u64) as usize;
        if self
            .loaded
            .as_ref()
            .is_none_or(|(loaded, _)| *loaded != index)
        {
            let bytes = self.store.read_chunk(&self.chunks[index])?;
            self.loaded = Some((index, bytes));
        }
        let (_, chunk) = self.loaded.as_ref().expect("loaded above");
        let within = (self.position % CHUNK_BYTES as u64) as usize;
        let available = chunk.len().saturating_sub(within);
        let count = available.min(out.len());
        out[..count].copy_from_slice(&chunk[within..within + count]);
        self.position += count as u64;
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
