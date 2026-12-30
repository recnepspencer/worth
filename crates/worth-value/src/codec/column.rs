//! Little-endian column encoding: the canonical bytes of stored values.

use super::kernel;
use super::{DecodeBudget, TypeFingerprint};
use crate::{BlobRef, Error};

mod admission;
mod frame;
mod opaque;
mod sequence;

pub use admission::{decode_admitted, decode_evolved, encode_column, ColumnBytes};

/// Whether a codec can carry entity references, including nested values.
/// Manual and opaque encodings require a decision at the storage boundary.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum References {
    None,
    Entities,
    Names,
    Both,
    Unknown,
}

impl References {
    pub const fn combine(self, other: Self) -> Self {
        match (self, other) {
            (Self::Unknown, _) | (_, Self::Unknown) => Self::Unknown,
            (Self::None, value) | (value, Self::None) => value,
            (Self::Entities, Self::Entities) => Self::Entities,
            (Self::Names, Self::Names) => Self::Names,
            _ => Self::Both,
        }
    }
}

/// A value with exactly one canonical little-endian column encoding.
///
/// Law 17: `decode(encode(v)) == Ok(v)` for every `v` within the decode's
/// [`DecodeBudget`], and any bytes `decode` accepts are exactly `encode` of
/// the value it returns. Implementations write fields in declaration order,
/// enum tags with [`ColumnWriter::write_tag_u8`] or
/// [`ColumnWriter::write_tag_u16`], and refuse anything else on decode;
/// they read nested values through [`ColumnReader::read`], which spends the
/// budget's depth.
///
/// An evolving type (one whose [`TypeFingerprint`] is framed) also names
/// its earlier layouts in [`Self::ADMITTED_HISTORICAL`] and decodes each in
/// [`Self::decode_layout`]. Only [`decode_evolved`] admits them; the
/// canonical [`decode_admitted`] accepts the current layout alone.
// v2-guard: law-trait
pub trait WorthBinaryValue: Sized {
    /// Identity of the type's byte layout; see [`TypeFingerprint`].
    const FINGERPRINT: TypeFingerprint;
    /// The fewest bytes any value encodes to. Must be at least 1: a
    /// zero-width element would let a length prefix claim unbounded work.
    const MIN_WIRE_BYTES: usize;
    /// Each earlier layout `(version, fingerprint)` an evolved decode
    /// admits; empty for a type that never evolved.
    const ADMITTED_HISTORICAL: &'static [(u16, TypeFingerprint)] = &[];

    fn encode(&self, out: &mut ColumnWriter) -> Result<(), Error>;

    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, Error>;

    /// Decodes the fields of the earlier layout `version`, one that
    /// [`Self::ADMITTED_HISTORICAL`] names, filling every later field
    /// with its declared default.
    fn decode_layout(input: &mut ColumnReader<'_>, version: u16) -> Result<Self, Error> {
        let _ = input;
        Err(Error::UnsupportedVersion { version })
    }
}

/// Accumulates one value's column bytes, within the depth and collection
/// items of [`DecodeBudget::STORED`]: a value nested deeper, or holding
/// more items, is refused with [`Error::OverBudget`] as it is written, so
/// every value [`encode_column`] admits decodes within that budget.
///
/// A type that could encode to no bytes at all does not build, so no length
/// prefix can claim unbounded work over an empty input:
///
/// ```compile_fail
/// use worth_value::{ColumnReader, ColumnWriter, Error, TypeFingerprint, WorthBinaryValue};
/// struct Nothing;
/// impl WorthBinaryValue for Nothing {
///     const FINGERPRINT: TypeFingerprint = TypeFingerprint::__derived_new("acme.nothing", 1);
///     const MIN_WIRE_BYTES: usize = 0;
///     fn encode(&self, _: &mut ColumnWriter) -> Result<(), Error> { Ok(()) }
///     fn decode(_: &mut ColumnReader<'_>) -> Result<Self, Error> { Ok(Nothing) }
/// }
/// worth_value::encode_column(&Nothing).unwrap();
/// ```
#[derive(Debug, Default)]
pub struct ColumnWriter {
    bytes: Vec<u8>,
    depth: u16,
    max_depth: u16,
    items: u64,
    blobs: Vec<BlobRef>,
}

impl ColumnWriter {
    /// The bytes a framed value's frame adds: a `u32` length and the
    /// layout's `u64` wire tag.
    pub const FRAME_BYTES: usize = 12;

    pub fn write<T: WorthBinaryValue>(&mut self, value: &T) -> Result<(), Error> {
        self.nested(value, T::FINGERPRINT.is_framed())
    }

    /// Writes `value` one nesting level deeper, within the stored depth,
    /// in a frame when `framed`.
    fn nested<T: WorthBinaryValue>(&mut self, value: &T, framed: bool) -> Result<(), Error> {
        const {
            assert!(
                T::MIN_WIRE_BYTES >= 1,
                "WorthBinaryValue types must encode to at least one byte"
            )
        };
        self.descend(|out| {
            if framed {
                out.frame(value)
            } else {
                value.encode(out)
            }
        })
    }

    fn descend(&mut self, write: impl FnOnce(&mut Self) -> Result<(), Error>) -> Result<(), Error> {
        let maximum = DecodeBudget::STORED.depth();
        if self.depth >= maximum {
            let maximum = u64::from(maximum);
            return Err(Error::OverBudget {
                what: "depth",
                maximum,
            });
        }
        self.depth += 1;
        self.max_depth = self.max_depth.max(self.depth);
        let written = write(self);
        self.depth -= 1;
        written
    }

    pub fn write_tag_u8(&mut self, tag: u8) {
        self.bytes.push(tag);
    }

    pub fn write_tag_u16(&mut self, tag: u16) {
        self.bytes.extend_from_slice(&tag.to_le_bytes());
    }

    pub(crate) fn put(&mut self, bytes: &[u8]) {
        self.bytes.extend_from_slice(bytes);
    }

    /// A blob reference, also recorded so the finished column can name
    /// every blob its value holds.
    pub(super) fn put_blob(&mut self, blob: &BlobRef) {
        self.put(&blob.to_bytes());
        self.blobs.push(*blob);
    }

    pub(super) fn put_u32(&mut self, value: u32) {
        let (b0, b1, b2, b3) = kernel::u32_to_le(value);
        self.bytes.extend_from_slice(&[b0, b1, b2, b3]);
    }

    pub(crate) fn put_bool(&mut self, value: bool) {
        self.bytes.push(kernel::bool_to_byte(value));
    }

    /// A `u32` count of collection items, spending them from the stored
    /// budget's items as [`ColumnReader`] does reading them back.
    pub(super) fn put_items(&mut self, count: usize) -> Result<(), Error> {
        let spent = self.items.saturating_add(worth_id::usize_to_u64(count));
        let maximum = DecodeBudget::STORED.items();
        if spent > maximum {
            return Err(Error::OverBudget {
                what: "items",
                maximum,
            });
        }
        self.items = spent;
        self.put_count(count)
    }

    /// A `u32` count; larger counts refuse.
    pub(super) fn put_count(&mut self, count: usize) -> Result<(), Error> {
        let count = u32::try_from(count).map_err(|_| Error::TooLarge {
            length: count,
            maximum: worth_id::u32_to_usize(u32::MAX),
        })?;
        self.put_u32(count);
        Ok(())
    }
}

/// Reads one value's column bytes, refusing every non-canonical form and
/// any read past its [`DecodeBudget`]. The first refusal latches: every
/// later read answers it again, so a decoder that recovers from a refusal
/// cannot read on, and the decode reports the first refusal whatever the
/// decoder returned.
///
/// A framed value is read inside its frame: reads past the frame's end are
/// refused as truncated, and the frame's layout must consume it exactly.
/// The frame's wire tag selects the layout: the current one, or under
/// [`decode_evolved`] one its type admits as historical.
#[derive(Debug)]
pub struct ColumnReader<'a> {
    bytes: &'a [u8],
    at: usize,
    depth: u16,
    items: u64,
    budget: DecodeBudget,
    failure: Option<Error>,
    evolved: bool,
}

impl<'a> ColumnReader<'a> {
    pub fn read<T: WorthBinaryValue>(&mut self) -> Result<T, Error> {
        const {
            assert!(
                T::MIN_WIRE_BYTES >= 1,
                "WorthBinaryValue types must encode to at least one byte"
            )
        };
        if T::FINGERPRINT.is_framed() {
            self.nested(Self::frame::<T>)
        } else {
            self.nested(T::decode)
        }
    }

    /// Runs `decode` one nesting level deeper, within the depth budget,
    /// latching its refusal.
    fn nested<R>(
        &mut self,
        decode: impl FnOnce(&mut Self) -> Result<R, Error>,
    ) -> Result<R, Error> {
        self.latched()?;
        if self.depth >= self.budget.depth() {
            let maximum = u64::from(self.budget.depth());
            return Err(self.fail(Error::OverBudget {
                what: "depth",
                maximum,
            }));
        }
        self.depth += 1;
        let value = decode(self);
        self.depth -= 1;
        self.latched()?;
        value.map_err(|error| self.fail(error))
    }

    /// The first refusal, if one latched.
    fn latched(&self) -> Result<(), Error> {
        self.failure.clone().map_or(Ok(()), Err)
    }

    /// Latches `error` unless a refusal came first; answers the first.
    fn fail(&mut self, error: Error) -> Error {
        self.failure.get_or_insert(error).clone()
    }

    pub fn read_tag_u8(&mut self) -> Result<u8, Error> {
        Ok(self.take_array::<1>()?[0])
    }

    pub fn read_tag_u16(&mut self) -> Result<u16, Error> {
        Ok(u16::from_le_bytes(self.take_array()?))
    }

    pub(crate) fn remaining(&self) -> usize {
        self.bytes.len() - self.at
    }

    pub(crate) fn take(&mut self, length: usize) -> Result<&'a [u8], Error> {
        self.latched()?;
        // `checked_span` proves `at <= end <= len`, so the `get` never misses.
        let span = kernel::checked_span(self.at, length, self.bytes.len())
            .and_then(|end| Some((end, self.bytes.get(self.at..end)?)));
        let Some((end, taken)) = span else {
            let available = self.remaining();
            return Err(self.fail(Error::Truncated {
                needed: length,
                available,
            }));
        };
        self.at = end;
        Ok(taken)
    }

    pub(super) fn take_array<const N: usize>(&mut self) -> Result<[u8; N], Error> {
        let mut array = [0; N];
        array.copy_from_slice(self.take(N)?);
        Ok(array)
    }

    pub(super) fn take_u32(&mut self) -> Result<u32, Error> {
        let [b0, b1, b2, b3] = self.take_array()?;
        Ok(kernel::u32_from_le(b0, b1, b2, b3))
    }

    pub(crate) fn take_bool(&mut self) -> Result<bool, Error> {
        let [byte] = self.take_array()?;
        match kernel::bool_from_byte(byte) {
            Some(value) => Ok(value),
            None => Err(self.fail(Error::InvalidBool { byte })),
        }
    }

    /// A `u32` length of a byte run, admitted only if it fits in what
    /// remains.
    pub(super) fn take_length(&mut self) -> Result<usize, Error> {
        self.take_count(1)
    }

    /// A `u32` count of collection items that each need `min_wire_bytes`,
    /// admitted only if all of them fit in what remains and in the
    /// budget's items.
    pub(super) fn take_items(&mut self, min_wire_bytes: usize) -> Result<usize, Error> {
        let count = self.take_count(min_wire_bytes)?;
        self.spend_items(count)?;
        Ok(count)
    }

    /// A `u32` count of fixed-width words that each need `min_wire_bytes`,
    /// admitted only if all of them fit in what remains.
    pub(super) fn take_count(&mut self, min_wire_bytes: usize) -> Result<usize, Error> {
        let count = self.take_u32()?;
        self.admit_count(count, min_wire_bytes)
    }

    fn admit_count(&mut self, count: u32, min_wire_bytes: usize) -> Result<usize, Error> {
        let remaining = self.remaining();
        match kernel::admit_count(count, remaining, min_wire_bytes.max(1)) {
            Some(count) => Ok(count),
            None => Err(self.fail(Error::CountExceedsInput {
                count: u64::from(count),
                remaining,
            })),
        }
    }

    /// Spends `count` of the budget's collection items.
    fn spend_items(&mut self, count: usize) -> Result<(), Error> {
        let spent = self.items.saturating_add(worth_id::usize_to_u64(count));
        if spent > self.budget.items() {
            let maximum = self.budget.items();
            return Err(self.fail(Error::OverBudget {
                what: "items",
                maximum,
            }));
        }
        self.items = spent;
        Ok(())
    }

    /// Reads a list as `read::<Vec<T>>()` does, one nesting level deep and
    /// under the same budget, handing each item to `push` in order. `start`
    /// takes the items' reservation as an empty `Vec<U>`, never above the
    /// verified ceiling, so a decoder keeping the items in a form of its own
    /// builds no `Vec<T>` first.
    pub fn read_list<T: WorthBinaryValue, U, L>(
        &mut self,
        start: impl FnOnce(Vec<U>) -> L,
        push: impl FnMut(&mut L, T),
    ) -> Result<L, Error> {
        self.nested(|input| input.list(start, push))
    }

    /// A list's count, admitted against what remains and the budget's
    /// items, then each item in order. `Vec<T>`'s decoder, already nested.
    pub(super) fn list<T: WorthBinaryValue, U, L>(
        &mut self,
        start: impl FnOnce(Vec<U>) -> L,
        push: impl FnMut(&mut L, T),
    ) -> Result<L, Error> {
        let count = self.take_items(T::MIN_WIRE_BYTES)?;
        self.elements(count, start, push)
    }

    fn elements<T: WorthBinaryValue, U, L>(
        &mut self,
        count: usize,
        start: impl FnOnce(Vec<U>) -> L,
        mut push: impl FnMut(&mut L, T),
    ) -> Result<L, Error> {
        let reserved = Self::reserve(count).map_err(|error| self.fail(error))?;
        let mut list = start(reserved);
        for _ in 0..count {
            push(&mut list, self.read()?);
        }
        Ok(list)
    }

    /// An empty vector whose reservation never exceeds the verified ceiling.
    pub(crate) fn reserve<T>(count: usize) -> Result<Vec<T>, Error> {
        let mut items = Vec::new();
        items
            .try_reserve_exact(kernel::prealloc_capacity(count))
            .map_err(|_| Error::AllocationFailed)?;
        Ok(items)
    }
}
