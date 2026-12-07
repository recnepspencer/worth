use std::io::{self, Read, Seek, SeekFrom};
use std::ops::Range;
use std::sync::Arc;

use worth_store::physical_runtime::{BlobError, BlobHead};

use super::{Manifest, CHUNK_BYTES};

pub struct MemoryBlobReader {
    manifest: Arc<Manifest>,
    position: u64,
}

impl MemoryBlobReader {
    pub(super) fn new(manifest: Arc<Manifest>) -> Self {
        Self {
            manifest,
            position: 0,
        }
    }

    pub fn head(&self) -> &BlobHead {
        &self.manifest.head
    }

    pub fn read_range(&mut self, range: Range<u64>, out: &mut [u8]) -> Result<usize, BlobError> {
        let range = self.head().range_for(range, out.len())?;
        let mut position = range.start;
        let mut written = 0;
        while position < range.end {
            let index = (position / CHUNK_BYTES as u64) as usize;
            let offset = (position % CHUNK_BYTES as u64) as usize;
            let chunk = &self.manifest.chunks[index][offset..];
            let count = ((range.end - position) as usize).min(chunk.len());
            out[written..written + count].copy_from_slice(&chunk[..count]);
            position += count as u64;
            written += count;
        }
        Ok(written)
    }
}

impl Read for MemoryBlobReader {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        let len = self.head().byte_len;
        if self.position >= len {
            return Ok(0);
        }
        let count = self.read_range(self.position..len, out)?;
        self.position += count as u64;
        Ok(count)
    }
}

impl Seek for MemoryBlobReader {
    fn seek(&mut self, from: SeekFrom) -> io::Result<u64> {
        let next = match from {
            SeekFrom::Start(position) => Some(position),
            SeekFrom::End(offset) => self.head().byte_len.checked_add_signed(offset),
            SeekFrom::Current(offset) => self.position.checked_add_signed(offset),
        };
        self.position = next.ok_or(BlobError::RangeOutOfBounds)?;
        Ok(self.position)
    }
}
