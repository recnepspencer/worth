//! A blob's object record: its length and chunk list, carried in the body
//! of an object frame (see `segment`).

use crate::blob::ChunkId;
use crate::little_endian::{LeReader, LeWriter};
use crate::Error;

pub(crate) struct ObjectRecord {
    pub(crate) len: u64,
    pub(crate) chunks: Vec<ChunkId>,
}

impl ObjectRecord {
    pub(crate) fn encode(&self) -> Result<Vec<u8>, Error> {
        let mut writer = LeWriter::with_capacity(12 + 32 * self.chunks.len());
        writer.u64(self.len).count(self.chunks.len())?;
        for chunk in &self.chunks {
            writer.bytes(chunk);
        }
        // The frame around the record carries its checksum.
        Ok(writer.finish())
    }

    pub(crate) fn decode(reader: &mut LeReader<'_>) -> Result<Self, Error> {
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
