//! A top-level column: one value behind its type's wire tag, encoded and
//! admitted canonically or, for stored field values, with its evolution.

use std::marker::PhantomData;

use super::{ColumnReader, ColumnWriter, DecodeBudget, WorthBinaryValue};
use crate::{BlobRef, Error, InlineBytes};

/// Column bytes known to hold a `T`. There is no conversion to or from
/// [`super::KeyBytes`]: column and ordered-key encodings never mix.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct ColumnBytes<T> {
    bytes: Vec<u8>,
    items: u64,
    max_depth: u16,
    blobs: Vec<BlobRef>,
    ty: PhantomData<fn() -> T>,
}

impl<T: WorthBinaryValue> ColumnBytes<T> {
    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes
    }

    pub fn into_vec(self) -> Vec<u8> {
        self.bytes
    }

    /// Every blob the value holds, in encoding order and once per mention.
    pub fn blobs(&self) -> &[BlobRef] {
        &self.blobs
    }

    pub(super) fn items(&self) -> u64 {
        self.items
    }

    pub(super) fn max_depth(&self) -> u16 {
        self.max_depth
    }

    /// The value, decoded within [`DecodeBudget::STORED`].
    pub fn decode(&self) -> Result<T, Error> {
        decode_admitted(&self.bytes, DecodeBudget::STORED)
    }
}

impl ColumnWriter {
    /// Writes pre-encoded [`ColumnBytes<T>`] without re-serializing `T`,
    /// enforcing the exact same depth and item budgets as [`Self::write`].
    pub fn write_column_bytes<T: WorthBinaryValue>(
        &mut self,
        encoded: &ColumnBytes<T>,
    ) -> Result<(), Error> {
        self.write_raw_column_bytes(
            encoded.as_bytes(),
            encoded.items(),
            encoded.max_depth(),
            T::FINGERPRINT.is_framed(),
        )?;
        self.blobs.extend_from_slice(encoded.blobs());
        Ok(())
    }

    fn write_raw_column_bytes(
        &mut self,
        raw: &[u8],
        items: u64,
        max_depth: u16,
        framed: bool,
    ) -> Result<(), Error> {
        let maximum_depth = DecodeBudget::STORED.depth();
        let peak = self.depth.saturating_add(max_depth);
        if peak > maximum_depth {
            return Err(Error::OverBudget {
                what: "depth",
                maximum: u64::from(maximum_depth),
            });
        }
        let spent = self.items.saturating_add(items);
        let maximum_items = DecodeBudget::STORED.items();
        if spent > maximum_items {
            return Err(Error::OverBudget {
                what: "items",
                maximum: maximum_items,
            });
        }
        self.items = spent;
        self.max_depth = self.max_depth.max(peak);
        if framed {
            self.put_count(raw.len())?;
            self.put(raw);
        } else {
            let body = raw.get(8..).ok_or(Error::Truncated {
                needed: 8,
                available: raw.len(),
            })?;
            self.put(body);
        }
        Ok(())
    }
}

/// The canonical column bytes of `value`: its type's wire tag, then its fields.
pub fn encode_column<T: WorthBinaryValue>(value: &T) -> Result<ColumnBytes<T>, Error> {
    let mut out = ColumnWriter::default();
    out.put(&T::FINGERPRINT.wire_tag().to_le_bytes());
    // The column's own tag names the layout, so the top level is unframed.
    out.nested(value, false)?;
    InlineBytes::admit_length(out.bytes.len())?;
    Ok(ColumnBytes {
        bytes: out.bytes,
        items: out.items,
        max_depth: out.max_depth,
        blobs: out.blobs,
        ty: PhantomData,
    })
}

/// Decodes exactly one `T` in its current layout within `budget`, refusing
/// input longer than the budget's bytes unread, a foreign or historical
/// fingerprint (nested frames included), trailing bytes, and the first
/// refusal any read latched, whatever `T`'s decoder made of it. Every byte
/// string it accepts is exactly `encode_column` of the value it returns.
pub fn decode_admitted<T: WorthBinaryValue>(
    bytes: &[u8],
    budget: DecodeBudget,
) -> Result<T, Error> {
    decode_top(bytes, budget, false)
}

/// Decodes exactly one `T` as [`decode_admitted`] does, but also admits
/// every earlier layout its type, or any framed type nested in it, names in
/// [`WorthBinaryValue::ADMITTED_HISTORICAL`], filling the fields those
/// layouts lack with their declared defaults. Stored field values are read
/// this way; re-encoding writes the current layout.
pub fn decode_evolved<T: WorthBinaryValue>(bytes: &[u8], budget: DecodeBudget) -> Result<T, Error> {
    decode_top(bytes, budget, true)
}

fn decode_top<T: WorthBinaryValue>(
    bytes: &[u8],
    budget: DecodeBudget,
    evolved: bool,
) -> Result<T, Error> {
    const {
        assert!(
            T::MIN_WIRE_BYTES >= 1,
            "WorthBinaryValue types must encode to at least one byte"
        )
    };
    if bytes.len() > budget.bytes() {
        let maximum = worth_id::usize_to_u64(budget.bytes());
        return Err(Error::OverBudget {
            what: "bytes",
            maximum,
        });
    }
    let mut input = ColumnReader {
        bytes,
        at: 0,
        depth: 0,
        items: 0,
        budget,
        failure: None,
        evolved,
    };
    let value = input.nested(ColumnReader::layout::<T>)?;
    match input.remaining() {
        0 => Ok(value),
        extra => Err(Error::TrailingBytes { extra }),
    }
}
