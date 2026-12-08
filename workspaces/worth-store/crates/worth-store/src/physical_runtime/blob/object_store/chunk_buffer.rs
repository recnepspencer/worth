use std::io::{ErrorKind, Read};

use sha2::{Digest, Sha256};

use super::{BlobError, BlobEtag};

pub(in crate::physical_runtime::blob) const CHUNK_BYTES: usize = 256 * 1024;
const MAX_OBJECT_BYTES: u64 = u32::MAX as u64 * CHUNK_BYTES as u64;

/// Frames bytes from every upload source in one reusable payload buffer.
/// Each full chunk leaves through the sink before the next bytes are read.
pub(in crate::physical_runtime::blob) struct BlobChunkBuffer {
    bytes: Vec<u8>,
    used: usize,
    size: u64,
    digest: Sha256,
    failed: bool,
}

pub(in crate::physical_runtime::blob) struct CompletedBlobContent {
    pub(in crate::physical_runtime::blob) etag: BlobEtag,
    pub(in crate::physical_runtime::blob) byte_len: u64,
    pub(in crate::physical_runtime::blob) chunk_count: u32,
}

impl BlobChunkBuffer {
    pub(in crate::physical_runtime::blob) fn new() -> Self {
        Self {
            bytes: vec![0; CHUNK_BYTES],
            used: 0,
            size: 0,
            digest: Sha256::new(),
            failed: false,
        }
    }

    pub(in crate::physical_runtime::blob) fn write_chunk(
        &mut self,
        mut bytes: &[u8],
        sink: &mut dyn FnMut(&[u8]) -> Result<(), BlobError>,
    ) -> Result<(), BlobError> {
        self.require_writable()?;
        while !bytes.is_empty() {
            let count = bytes.len().min(CHUNK_BYTES - self.used);
            self.bytes[self.used..self.used + count].copy_from_slice(&bytes[..count]);
            self.advance(count, sink)?;
            bytes = &bytes[count..];
        }
        Ok(())
    }

    pub(in crate::physical_runtime::blob) fn copy_from_reader(
        &mut self,
        source: &mut dyn Read,
        sink: &mut dyn FnMut(&[u8]) -> Result<(), BlobError>,
    ) -> Result<u64, BlobError> {
        self.require_writable()?;
        let start = self.size;
        loop {
            match source.read(&mut self.bytes[self.used..]) {
                Ok(0) => return Ok(self.size - start),
                Ok(count) => self.advance(count, sink)?,
                Err(error) if error.kind() == ErrorKind::Interrupted => continue,
                Err(error) => {
                    self.failed = true;
                    return Err(BlobError::SourceRead(error));
                }
            }
        }
    }

    pub(in crate::physical_runtime::blob) fn finish(
        mut self,
        sink: &mut dyn FnMut(&[u8]) -> Result<(), BlobError>,
    ) -> Result<CompletedBlobContent, BlobError> {
        self.require_writable()?;
        if self.used != 0 {
            self.flush(sink)?;
        }
        Ok(CompletedBlobContent {
            etag: BlobEtag::from_bytes(self.digest.finalize().into()),
            byte_len: self.size,
            chunk_count: self.size.div_ceil(CHUNK_BYTES as u64) as u32,
        })
    }

    fn require_writable(&self) -> Result<(), BlobError> {
        if self.failed {
            Err(BlobError::UploadFailed)
        } else {
            Ok(())
        }
    }

    fn advance(
        &mut self,
        count: usize,
        sink: &mut dyn FnMut(&[u8]) -> Result<(), BlobError>,
    ) -> Result<(), BlobError> {
        let Some(size) = self
            .size
            .checked_add(count as u64)
            .filter(|size| *size <= MAX_OBJECT_BYTES)
        else {
            self.failed = true;
            return Err(BlobError::ObjectTooLarge);
        };
        self.size = size;
        self.used += count;
        if self.used == CHUNK_BYTES {
            self.flush(sink)?;
        }
        Ok(())
    }

    fn flush(
        &mut self,
        sink: &mut dyn FnMut(&[u8]) -> Result<(), BlobError>,
    ) -> Result<(), BlobError> {
        let bytes = &self.bytes[..self.used];
        if let Err(error) = sink(bytes) {
            self.failed = true;
            return Err(error);
        }
        self.digest.update(bytes);
        self.used = 0;
        Ok(())
    }
}
