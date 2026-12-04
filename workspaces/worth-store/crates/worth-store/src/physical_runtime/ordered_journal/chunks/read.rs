//! Open manifest members from the same protected root that selected this
//! journal entry. Hold at most one open chunk session.

use sha2::{Digest, Sha256};

use super::{ChunkLocator, LOCATOR_BYTES};
use crate::physical_runtime::{
    OrderedJournalReadFailure as Failure, PhysicalRecordId, PhysicalRecordReader, RecordByteLimit,
    RecordReadLimits, RecordReadSession,
};

pub(in super::super) struct ChunkRead {
    reader: PhysicalRecordReader,
    left: u32,
    current: Option<RecordReadSession>,
    unread: u64,
}

impl ChunkRead {
    pub(in super::super) fn new(reader: PhysicalRecordReader, left: u32) -> Self {
        Self {
            reader,
            left,
            current: None,
            unread: 0,
        }
    }

    pub(in super::super) fn read(
        &mut self,
        manifest: &mut RecordReadSession,
        record_digest: &mut Sha256,
        remaining: u64,
        buffer: &mut [u8],
    ) -> Result<usize, Failure> {
        if self.current.is_none() {
            let mut locator = [0; LOCATOR_BYTES];
            if self.left == 0 {
                return Err(Failure::Damaged);
            }
            fill(manifest, &mut locator)?;
            record_digest.update(locator);
            let chunk = ChunkLocator::decode(locator).ok_or(Failure::Damaged)?;
            let length = u32::try_from(chunk.bytes)
                .ok()
                .and_then(RecordByteLimit::new)
                .ok_or(Failure::Damaged)?;
            if chunk.bytes > remaining || (self.left == 1) != (chunk.bytes == remaining) {
                return Err(Failure::Damaged);
            }
            self.current = Some(
                self.reader
                    .open(
                        PhysicalRecordId::from_persisted(chunk.record),
                        RecordReadLimits::new(length),
                    )
                    .map_err(Failure::Open)?,
            );
            self.unread = chunk.bytes;
            self.left -= 1;
        }
        let chunk = self
            .current
            .as_mut()
            .expect("chunk locators open exactly one session");
        let bound = buffer.len().min(self.unread as usize);
        let read = chunk
            .read_next(&mut buffer[..bound])
            .map_err(Failure::Stream)?;
        if read == 0 {
            return Err(Failure::Damaged);
        }
        self.unread -= read as u64;
        if self.unread == 0 {
            if chunk.read_next(&mut [0; 1]).map_err(Failure::Stream)? != 0 {
                return Err(Failure::Damaged);
            }
            self.current = None;
        }
        Ok(read)
    }

    pub(in super::super) fn finished(&self) -> bool {
        self.left == 0 && self.current.is_none()
    }
}

fn fill(session: &mut RecordReadSession, mut buffer: &mut [u8]) -> Result<(), Failure> {
    while !buffer.is_empty() {
        let read = session.read_next(buffer).map_err(Failure::Stream)?;
        if read == 0 {
            return Err(Failure::Damaged);
        }
        buffer = &mut buffer[read..];
    }
    Ok(())
}
