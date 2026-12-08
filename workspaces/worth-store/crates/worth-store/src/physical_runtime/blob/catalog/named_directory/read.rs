use std::io::{self, Read, Seek, SeekFrom};
use std::ops::Range;

use sha2::{Digest, Sha256};

use crate::physical_runtime::blob::{object_store::chunk_buffer::CHUNK_BYTES, BlobError, BlobHead};
use crate::physical_runtime::{PhysicalRecordReader, ServingPhysicalRuntime};

use super::super::named_chunks::chunk_at;
use super::super::named_commit::staged_payload;
use super::super::named_dedupe::load_chunk_frame;
use super::super::named_manifest::NamedBlobManifest;
use super::BlobHold;

/// A read lease of the selected Store root, retained across overwrites and
/// deletion. Each range reads only the intersecting chunks.
pub struct DirectoryBlobReader<'runtime> {
    runtime: &'runtime ServingPhysicalRuntime,
    reader: PhysicalRecordReader,
    manifest: NamedBlobManifest,
    position: u64,
    chunk: Option<(u64, Vec<u8>)>,
    _hold: BlobHold<'runtime>,
}

impl<'runtime> DirectoryBlobReader<'runtime> {
    pub(super) fn new(
        runtime: &'runtime ServingPhysicalRuntime,
        reader: PhysicalRecordReader,
        hold: BlobHold<'runtime>,
        manifest: NamedBlobManifest,
    ) -> Self {
        Self {
            runtime,
            reader,
            manifest,
            position: 0,
            chunk: None,
            _hold: hold,
        }
    }

    pub fn head(&self) -> &BlobHead {
        &self.manifest.head
    }

    pub fn read_range(&mut self, range: Range<u64>, output: &mut [u8]) -> Result<usize, BlobError> {
        let runtime = self.runtime;
        let _operation = runtime
            .enter_serving_operation()
            .map_err(|_| BlobError::StorageUnavailable)?;
        let range = self.head().range_for(range, output.len())?;
        if range.is_empty() {
            return Ok(0);
        }
        let mut position = range.start;
        let mut written = 0;
        while position < range.end {
            let offset = (position % CHUNK_BYTES as u64) as usize;
            let bytes = self.chunk(position - offset as u64)?;
            let remaining = bytes
                .get(offset..)
                .filter(|slice| !slice.is_empty())
                .ok_or(BlobError::StorageUnavailable)?;
            let count = remaining.len().min((range.end - position) as usize);
            output[written..written + count].copy_from_slice(&remaining[..count]);
            position += count as u64;
            written += count;
        }
        Ok(written)
    }

    fn chunk(&mut self, start: u64) -> Result<&[u8], BlobError> {
        if self
            .chunk
            .as_ref()
            .is_none_or(|(offset, _)| *offset != start)
        {
            drop(self.chunk.take());
            let tree = self.manifest.tree.ok_or(BlobError::StorageUnavailable)?;
            let size = self.head().byte_len;
            let entry = chunk_at(&self.reader, tree, size, start)?;
            let record = load_chunk_frame(&self.reader, entry.record())?;
            let bytes = staged_payload(&record)?;
            let digest: [u8; 32] = Sha256::digest(bytes).into();
            if digest != entry.digest()
                || bytes.len() as u64 != entry.covered_bytes()
                || bytes.len() as u64 != (size - start).min(CHUNK_BYTES as u64)
            {
                return Err(BlobError::StorageUnavailable);
            }
            self.chunk = Some((start, record));
        }
        staged_payload(&self.chunk.as_ref().expect("loaded the selected chunk").1)
    }
}

impl Read for DirectoryBlobReader<'_> {
    fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
        let len = self.head().byte_len;
        if self.position >= len {
            return Ok(0);
        }
        let count = self.read_range(self.position..len, output)?;
        self.position += count as u64;
        Ok(count)
    }
}

impl Seek for DirectoryBlobReader<'_> {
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
