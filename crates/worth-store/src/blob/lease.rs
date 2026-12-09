//! The `WRSTLSE1` staging lease record: a resumable upload's progress.
//!
//! A lease names the chunks its writer has durably stored, in order. It is
//! rewritten (atomically) after every stored chunk, so after a crash the
//! upload resumes from its last whole chunk. A lease never owns its chunks:
//! dropping a lease drops only the record, because an identical chunk may
//! belong to a concurrent writer's blob.

use crate::blob::{ChunkId, LeaseId, LEASES_DIR};
use crate::little_endian::{LeReader, LeWriter};
use crate::Error;

const MAGIC: &[u8; 8] = b"WRSTLSE1";

#[derive(Clone)]
pub(crate) struct LeaseRecord {
    pub(crate) lease: LeaseId,
    /// The recovery epoch the lease was opened in.
    pub(crate) created_epoch: u32,
    pub(crate) chunks: Vec<ChunkId>,
    /// Bytes held by `chunks`.
    pub(crate) len: u64,
}

pub(crate) fn lease_name(lease: LeaseId) -> String {
    format!("{LEASES_DIR}/{:016x}", lease.get())
}

pub(crate) fn parse_lease(file: &str) -> Option<LeaseId> {
    (file.len() == 16)
        .then(|| u64::from_str_radix(file, 16).ok())
        .flatten()
        .map(LeaseId::new)
}

impl LeaseRecord {
    pub(crate) fn encode(&self) -> Result<Vec<u8>, Error> {
        let mut writer = LeWriter::with_capacity(40 + 32 * self.chunks.len());
        writer
            .bytes(MAGIC)
            .u64(self.lease.get())
            .u32(self.created_epoch)
            .u64(self.len);
        writer.count(self.chunks.len())?;
        for chunk in &self.chunks {
            writer.bytes(chunk);
        }
        Ok(writer.finish_with_crc())
    }

    pub(crate) fn decode(name: &str, bytes: &[u8]) -> Result<Self, Error> {
        let mut reader = LeReader::checked(name, bytes)?;
        reader.expect(MAGIC, "not a WRSTLSE1 lease")?;
        let lease = LeaseId::new(reader.u64()?);
        let created_epoch = reader.u32()?;
        let len = reader.u64()?;
        let count = reader.count(32)?;
        let mut chunks = Vec::with_capacity(count);
        for _ in 0..count {
            chunks.push(reader.array()?);
        }
        reader.end()?;
        Ok(Self {
            lease,
            created_epoch,
            chunks,
            len,
        })
    }
}
