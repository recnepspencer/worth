//! Framed values: how an evolving type is written nested, and how a
//! frame's wire tag selects the layout its bytes are read as.

use super::{kernel, ColumnReader, ColumnWriter, WorthBinaryValue};
use crate::Error;

impl ColumnWriter {
    /// `value` as a `u32` byte length, then its layout's wire tag and its
    /// fields, the length counting the tag and the fields.
    pub(super) fn frame<T: WorthBinaryValue>(&mut self, value: &T) -> Result<(), Error> {
        let start = self.bytes.len();
        self.put_u32(0);
        self.put(&T::FINGERPRINT.wire_tag().to_le_bytes());
        value.encode(self)?;
        let length = self.bytes.len().saturating_sub(start.saturating_add(4));
        let length = u32::try_from(length).map_err(|_| Error::TooLarge {
            length,
            maximum: worth_id::u32_to_usize(u32::MAX),
        })?;
        let (b0, b1, b2, b3) = kernel::u32_to_le(length);
        if let Some(prefix) = self.bytes.get_mut(start..start.saturating_add(4)) {
            prefix.copy_from_slice(&[b0, b1, b2, b3]);
        }
        Ok(())
    }
}

impl ColumnReader<'_> {
    /// A framed `T`: a `u32` length admitted against what remains, then
    /// its layout read within exactly that many bytes.
    pub(super) fn frame<T: WorthBinaryValue>(&mut self) -> Result<T, Error> {
        let length = self.take_length()?;
        let outer = self.bytes;
        let end = self.at.saturating_add(length);
        // `take_length` admitted `length` against what remains.
        self.bytes = outer.get(..end).unwrap_or(outer);
        let value = self.layout::<T>();
        let extra = self.remaining();
        self.bytes = outer;
        let value = value?;
        match extra {
            0 => Ok(value),
            extra => Err(self.fail(Error::TrailingBytes { extra })),
        }
    }

    /// A wire tag, then the fields of the layout it names: the current
    /// layout, or under [`decode_evolved`](super::decode_evolved) an admitted historical one.
    pub(super) fn layout<T: WorthBinaryValue>(&mut self) -> Result<T, Error> {
        let found = u64::from_le_bytes(self.take_array()?);
        let expected = T::FINGERPRINT.wire_tag();
        if found == expected {
            return T::decode(self);
        }
        let historical = T::ADMITTED_HISTORICAL
            .iter()
            .find(|(_, layout)| layout.wire_tag() == found);
        match historical {
            Some((version, _)) if self.evolved => T::decode_layout(self, *version),
            _ => Err(self.fail(Error::FingerprintMismatch { expected, found })),
        }
    }
}
