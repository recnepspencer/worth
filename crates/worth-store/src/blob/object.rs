//! The `WRSTBLB1` object record: a blob's length and chunk list.

use crate::blob::ChunkId;
use crate::little_endian::{LeReader, LeWriter};
use crate::Error;

const MAGIC: &[u8; 8] = b"WRSTBLB1";

pub(crate) struct ObjectRecord {
    pub(crate) len: u64,
    pub(crate) chunks: Vec<ChunkId>,
}

impl ObjectRecord {
    pub(crate) fn encode(&self) -> Vec<u8> {
        let mut writer = LeWriter::with_capacity(24 + 32 * self.chunks.len());
        writer
            .bytes(MAGIC)
            .u64(self.len)
            .u32(self.chunks.len() as u32);
        for chunk in &self.chunks {
            writer.bytes(chunk);
        }
        writer.finish_with_crc()
    }

    pub(crate) fn decode(name: &str, bytes: &[u8]) -> Result<Self, Error> {
        let mut reader = LeReader::checked(name, bytes)?;
        reader.expect(MAGIC, "not a WRSTBLB1 object")?;
        let len = reader.u64()?;
        let count = reader.count(32)?;
        let mut chunks = Vec::with_capacity(count);
        for _ in 0..count {
            chunks.push(reader.array()?);
        }
        reader.end()?;
        Ok(Self { len, chunks })
    }
}
