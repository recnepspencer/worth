//! Opaque byte payloads: a `u32` length and the bytes, bounded by the
//! payload type's declared maximum on both sides of the codec.

use super::{ColumnReader, ColumnWriter};
use crate::{Error, InlineBytes};

impl ColumnWriter {
    /// The largest `max_bytes` an opaque payload type may declare: the
    /// column bound less a column's wire tag and the payload's length.
    pub const MAX_OPAQUE_BYTES: usize = InlineBytes::MAXIMUM_LENGTH - 12;

    /// Writes an opaque payload of at most `max_bytes` bytes. A longer one,
    /// or one that would take the column past its bound with what is
    /// already written, is refused before anything is reserved or copied.
    pub fn write_opaque(&mut self, bytes: &[u8], max_bytes: usize) -> Result<(), Error> {
        admit(bytes.len(), max_bytes)?;
        let growth = bytes.len().saturating_add(4);
        InlineBytes::admit_length(self.bytes.len().saturating_add(growth))?;
        self.bytes
            .try_reserve_exact(growth)
            .map_err(|_| Error::AllocationFailed)?;
        self.put_count(bytes.len())?;
        self.put(bytes);
        Ok(())
    }
}

impl ColumnReader<'_> {
    /// Reads an opaque payload of at most `max_bytes` bytes. Its length is
    /// admitted against what remains and against `max_bytes` before
    /// anything is reserved for it.
    pub fn read_opaque(&mut self, max_bytes: usize) -> Result<Vec<u8>, Error> {
        let length = self.take_length()?;
        admit(length, max_bytes).map_err(|error| self.fail(error))?;
        let bytes = self.take(length)?;
        let mut payload = Vec::new();
        payload
            .try_reserve_exact(length)
            .map_err(|_| self.fail(Error::AllocationFailed))?;
        payload.extend_from_slice(bytes);
        Ok(payload)
    }
}

fn admit(length: usize, maximum: usize) -> Result<(), Error> {
    if length > maximum {
        return Err(Error::TooLarge { length, maximum });
    }
    Ok(())
}
