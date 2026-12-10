//! Little-endian column encoding: the canonical bytes of stored values.

use std::marker::PhantomData;

use super::kernel;
use super::TypeFingerprint;
use crate::{Error, InlineBytes};

/// A value with exactly one canonical little-endian column encoding.
///
/// Law 17: `decode(encode(v)) == Ok(v)`, and any bytes `decode` accepts are
/// exactly `encode` of the value it returns. Implementations write fields in
/// declaration order, enum tags with [`ColumnWriter::write_tag_u8`] or
/// [`ColumnWriter::write_tag_u16`], and refuse anything else on decode.
// v2-guard: law-trait
pub trait WorthBinaryValue: Sized {
    /// Identity of the type's byte layout; see [`TypeFingerprint`].
    const FINGERPRINT: TypeFingerprint;
    /// The fewest bytes any value encodes to. Must be at least 1: a
    /// zero-width element would let a length prefix claim unbounded work.
    const MIN_WIRE_BYTES: usize;

    fn encode(&self, out: &mut ColumnWriter) -> Result<(), Error>;

    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, Error>;
}

/// Accumulates one value's column bytes.
///
/// A type that could encode to no bytes at all does not build, so no length
/// prefix can claim unbounded work over an empty input:
///
/// ```compile_fail
/// use worth_value::{ColumnReader, ColumnWriter, Error, TypeFingerprint, WorthBinaryValue};
/// struct Nothing;
/// impl WorthBinaryValue for Nothing {
///     const FINGERPRINT: TypeFingerprint = TypeFingerprint::new("acme.nothing", 1);
///     const MIN_WIRE_BYTES: usize = 0;
///     fn encode(&self, _: &mut ColumnWriter) -> Result<(), Error> { Ok(()) }
///     fn decode(_: &mut ColumnReader<'_>) -> Result<Self, Error> { Ok(Nothing) }
/// }
/// worth_value::encode_column(&Nothing).unwrap();
/// ```
#[derive(Debug, Default)]
pub struct ColumnWriter {
    bytes: Vec<u8>,
}

impl ColumnWriter {
    pub fn write<T: WorthBinaryValue>(&mut self, value: &T) -> Result<(), Error> {
        const {
            assert!(
                T::MIN_WIRE_BYTES >= 1,
                "WorthBinaryValue types must encode to at least one byte"
            )
        };
        value.encode(self)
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

    pub(crate) fn put_u32(&mut self, value: u32) {
        let (b0, b1, b2, b3) = kernel::u32_to_le(value);
        self.bytes.extend_from_slice(&[b0, b1, b2, b3]);
    }

    pub(crate) fn put_bool(&mut self, value: bool) {
        self.bytes.push(kernel::bool_to_byte(value));
    }

    /// A `u32` element count; larger collections refuse.
    pub(crate) fn put_count(&mut self, count: usize) -> Result<(), Error> {
        let count = u32::try_from(count).map_err(|_| Error::TooLarge {
            length: count,
            maximum: worth_id::u32_to_usize(u32::MAX),
        })?;
        self.put_u32(count);
        Ok(())
    }
}

/// Reads one value's column bytes, refusing every non-canonical form.
#[derive(Debug)]
pub struct ColumnReader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> ColumnReader<'a> {
    pub fn read<T: WorthBinaryValue>(&mut self) -> Result<T, Error> {
        const {
            assert!(
                T::MIN_WIRE_BYTES >= 1,
                "WorthBinaryValue types must encode to at least one byte"
            )
        };
        T::decode(self)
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
        // `checked_span` proves `at <= end <= len`, so the `get` never misses.
        let span = kernel::checked_span(self.at, length, self.bytes.len())
            .and_then(|end| Some((end, self.bytes.get(self.at..end)?)));
        let Some((end, taken)) = span else {
            return Err(Error::Truncated {
                needed: length,
                available: self.remaining(),
            });
        };
        self.at = end;
        Ok(taken)
    }

    pub(crate) fn take_array<const N: usize>(&mut self) -> Result<[u8; N], Error> {
        let mut array = [0; N];
        array.copy_from_slice(self.take(N)?);
        Ok(array)
    }

    pub(crate) fn take_u32(&mut self) -> Result<u32, Error> {
        let [b0, b1, b2, b3] = self.take_array()?;
        Ok(kernel::u32_from_le(b0, b1, b2, b3))
    }

    pub(crate) fn take_bool(&mut self) -> Result<bool, Error> {
        let [byte] = self.take_array()?;
        kernel::bool_from_byte(byte).ok_or(Error::InvalidBool { byte })
    }

    /// A `u32` count of elements that each need `min_wire_bytes`, admitted
    /// only if all of them can fit in what remains.
    pub(crate) fn take_count(&mut self, min_wire_bytes: usize) -> Result<usize, Error> {
        let count = self.take_u32()?;
        let remaining = self.remaining();
        kernel::admit_count(count, remaining, min_wire_bytes.max(1)).ok_or(
            Error::CountExceedsInput {
                count: u64::from(count),
                remaining,
            },
        )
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

/// Column bytes known to hold a `T`. There is no conversion to or from
/// [`super::KeyBytes`]: column and ordered-key encodings never mix.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct ColumnBytes<T> {
    bytes: Vec<u8>,
    ty: PhantomData<fn() -> T>,
}

impl<T: WorthBinaryValue> ColumnBytes<T> {
    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes
    }

    pub fn into_vec(self) -> Vec<u8> {
        self.bytes
    }

    pub fn decode(&self) -> Result<T, Error> {
        decode_column(&self.bytes)
    }
}

/// The canonical column bytes of `value`: its type's wire tag, then its fields.
pub fn encode_column<T: WorthBinaryValue>(value: &T) -> Result<ColumnBytes<T>, Error> {
    let mut out = ColumnWriter::default();
    out.put(&T::FINGERPRINT.wire_tag().to_le_bytes());
    out.write(value)?;
    InlineBytes::admit_length(out.bytes.len())?;
    Ok(ColumnBytes {
        bytes: out.bytes,
        ty: PhantomData,
    })
}

/// Decodes exactly one `T`, refusing a foreign fingerprint or trailing bytes.
pub fn decode_column<T: WorthBinaryValue>(bytes: &[u8]) -> Result<T, Error> {
    let mut input = ColumnReader { bytes, at: 0 };
    let found = u64::from_le_bytes(input.take_array()?);
    let expected = T::FINGERPRINT.wire_tag();
    if found != expected {
        return Err(Error::FingerprintMismatch { expected, found });
    }
    let value = input.read::<T>()?;
    match input.remaining() {
        0 => Ok(value),
        extra => Err(Error::TrailingBytes { extra }),
    }
}
