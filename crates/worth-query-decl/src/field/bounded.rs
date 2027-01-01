//! Text and bytes with a declared byte bound.
//!
//! Both share the wire form and fingerprint of their unbounded column
//! encoding, so raising a bound reads every existing value; decoding refuses
//! a value longer than the bound.

use std::fmt;

use worth_value::{
    ColumnReader, ColumnWriter, KeyReader, KeyWriter, OrderedKey, TypeFingerprint, Value,
    ValueKind, WorthBinaryValue,
};

use super::{kind_mismatch, FieldShape, FieldType};
use crate::Error;

fn admit(length: usize, maximum: usize) -> Result<(), worth_value::Error> {
    if length > maximum {
        return Err(worth_value::Error::TooLarge { length, maximum });
    }
    Ok(())
}

/// UTF-8 text of at most `N` bytes.
#[derive(Clone, Debug, Default, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct BoundedString<const N: usize>(String);

impl<const N: usize> BoundedString<N> {
    pub const MAX_BYTES: usize = N;

    pub fn new(text: impl Into<String>) -> Result<Self, Error> {
        let text = text.into();
        admit(text.len(), N)?;
        Ok(Self(text))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn into_string(self) -> String {
        self.0
    }
}

/// A revealed secret text wipes its bytes when it is dropped.
impl<const N: usize> zeroize::Zeroize for BoundedString<N> {
    fn zeroize(&mut self) {
        self.0.zeroize();
    }
}

impl<const N: usize> fmt::Display for BoundedString<N> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl<const N: usize> WorthBinaryValue for BoundedString<N> {
    /// The bound is part of the layout's identity, so a value nesting
    /// `BoundedString<16>` never decodes as one nesting `BoundedString<64>`.
    const FINGERPRINT: TypeFingerprint =
        bounded(TypeFingerprint::__derived_new("worth.bounded_string", 1), N);
    const MIN_WIRE_BYTES: usize = String::MIN_WIRE_BYTES;

    fn encode(&self, out: &mut ColumnWriter) -> Result<(), worth_value::Error> {
        out.write(&self.0)
    }

    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, worth_value::Error> {
        let text: String = input.read()?;
        admit(text.len(), N)?;
        Ok(Self(text))
    }
}

impl<const N: usize> OrderedKey for BoundedString<N> {
    fn encode_key(&self, out: &mut KeyWriter) {
        out.write(&self.0);
    }

    fn decode_key(input: &mut KeyReader<'_>) -> Result<Self, worth_value::Error> {
        let text: String = input.read()?;
        admit(text.len(), N)?;
        Ok(Self(text))
    }
}

impl<const N: usize> FieldType for BoundedString<N> {
    const SHAPE: FieldShape = FieldShape::stored(ValueKind::Text).keyed().text();
    const IDENTITY: TypeFingerprint = Self::FINGERPRINT;

    fn to_value(self) -> Result<Value, Error> {
        Ok(Value::text(self.0))
    }

    fn from_value(value: &Value) -> Result<Self, Error> {
        let Value::Text(text) = value else {
            return Err(kind_mismatch(ValueKind::Text, value));
        };
        Self::new(&**text)
    }
}

/// At most `N` bytes stored inline in the row; larger payloads belong in a
/// [`super::BlobField`].
#[derive(Clone, Debug, Default, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct InlineBytes<const N: usize>(worth_value::RawBytes);

impl<const N: usize> InlineBytes<N> {
    pub const MAX_BYTES: usize = N;

    pub fn new(bytes: impl Into<Vec<u8>>) -> Result<Self, Error> {
        Ok(Self::bounded(worth_value::RawBytes::try_new(
            bytes.into(),
        )?)?)
    }

    pub fn as_bytes(&self) -> &[u8] {
        self.0.as_bytes()
    }

    pub fn to_vec(&self) -> Vec<u8> {
        self.0.to_vec()
    }

    pub(crate) fn into_raw_bytes(self) -> worth_value::RawBytes {
        self.0
    }

    fn bounded(bytes: worth_value::RawBytes) -> Result<Self, worth_value::Error> {
        admit(bytes.len(), N)?;
        Ok(Self(bytes))
    }
}

impl<const N: usize> WorthBinaryValue for InlineBytes<N> {
    const FINGERPRINT: TypeFingerprint =
        bounded(TypeFingerprint::__derived_new("worth.inline_bytes", 1), N);
    const MIN_WIRE_BYTES: usize = worth_value::RawBytes::MIN_WIRE_BYTES;

    fn encode(&self, out: &mut ColumnWriter) -> Result<(), worth_value::Error> {
        out.write(&self.0)
    }

    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, worth_value::Error> {
        Self::bounded(input.read()?)
    }
}

impl<const N: usize> OrderedKey for InlineBytes<N> {
    fn encode_key(&self, out: &mut KeyWriter) {
        out.write(&self.0);
    }

    fn decode_key(input: &mut KeyReader<'_>) -> Result<Self, worth_value::Error> {
        Self::bounded(input.read()?)
    }
}

impl<const N: usize> FieldType for InlineBytes<N> {
    const SHAPE: FieldShape = FieldShape::stored(ValueKind::Bytes).keyed();
    const IDENTITY: TypeFingerprint = Self::FINGERPRINT;

    fn to_value(self) -> Result<Value, Error> {
        Ok(Value::Bytes(self.0))
    }

    fn from_value(value: &Value) -> Result<Self, Error> {
        let Value::Bytes(bytes) = value else {
            return Err(kind_mismatch(ValueKind::Bytes, value));
        };
        Ok(Self::bounded(bytes.clone())?)
    }
}

/// `identity` refined by a size bound, so `BoundedString<16>` and
/// `BoundedString<64>` are different field types.
///
/// The bound folds in as the four 16-bit quarters of its 64-bit value, low
/// quarter first.
const fn bounded(identity: TypeFingerprint, bound: usize) -> TypeFingerprint {
    let bytes = bound.to_le_bytes();
    identity
        .__derived_variant(quarter(&bytes, 0), "bound")
        .__derived_variant(quarter(&bytes, 2), "bound")
        .__derived_variant(quarter(&bytes, 4), "bound")
        .__derived_variant(quarter(&bytes, 6), "bound")
}

/// The little-endian `u16` at byte `at` of a `usize`'s bytes. Bytes past a
/// 32-bit `usize` read as zero, the zero-extension to 64 bits.
const fn quarter(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([byte_or_zero(bytes, at), byte_or_zero(bytes, at + 1)])
}

const fn byte_or_zero(bytes: &[u8], at: usize) -> u8 {
    match bytes.split_at_checked(at) {
        Some((_, [byte, ..])) => *byte,
        Some((_, [])) | None => 0,
    }
}

/// Display text bounded by its UTF-8 byte length. A label can be indexed
/// and compared, but has no emission key or reference authority.
#[derive(Clone, Debug, Default, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct Label<const N: usize>(BoundedString<N>);

impl<const N: usize> Label<N> {
    pub fn new(text: &str) -> Result<Self, Error> {
        admit(text.len(), N)?;
        Ok(Self(BoundedString(text.to_owned())))
    }
    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }
}
impl<const N: usize> fmt::Display for Label<N> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}
impl<const N: usize> WorthBinaryValue for Label<N> {
    const FINGERPRINT: TypeFingerprint =
        bounded(TypeFingerprint::__derived_new("worth.label", 1), N);
    const MIN_WIRE_BYTES: usize = String::MIN_WIRE_BYTES;
    fn encode(&self, out: &mut ColumnWriter) -> Result<(), worth_value::Error> {
        self.0.encode(out)
    }
    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, worth_value::Error> {
        BoundedString::decode(input).map(Self)
    }
}
impl<const N: usize> OrderedKey for Label<N> {
    fn encode_key(&self, out: &mut KeyWriter) {
        self.0.encode_key(out);
    }
    fn decode_key(input: &mut KeyReader<'_>) -> Result<Self, worth_value::Error> {
        BoundedString::decode_key(input).map(Self)
    }
}
impl<const N: usize> FieldType for Label<N> {
    const SHAPE: FieldShape = BoundedString::<N>::SHAPE;
    const IDENTITY: TypeFingerprint = Self::FINGERPRINT;
    fn to_value(self) -> Result<Value, Error> {
        self.0.to_value()
    }
    fn from_value(value: &Value) -> Result<Self, Error> {
        BoundedString::from_value(value).map(Self)
    }
}

/// An immutable sequence with at most N members. The decoder checks N
/// before reservation and also charges the shared depth and item budgets.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct BoundedVec<T, const N: usize>(Vec<T>);
impl<T, const N: usize> Default for BoundedVec<T, N> {
    fn default() -> Self {
        Self(Vec::new())
    }
}
impl<T, const N: usize> BoundedVec<T, N> {
    pub fn try_extend(&mut self, items: impl IntoIterator<Item = T>) -> Result<(), Error> {
        for item in items {
            self.try_push(item)?;
        }
        Ok(())
    }
    /// Append one member only if it still fits the declared bound.
    pub fn try_push(&mut self, item: T) -> Result<(), Error> {
        admit(self.0.len().saturating_add(1), N)?;
        self.0.push(item);
        Ok(())
    }
    pub fn new(items: Vec<T>) -> Result<Self, Error> {
        admit(items.len(), N)?;
        Ok(Self(items))
    }
    pub fn as_slice(&self) -> &[T] {
        &self.0
    }
}
impl<T, const N: usize> std::ops::Deref for BoundedVec<T, N> {
    type Target = [T];
    fn deref(&self) -> &Self::Target {
        self.as_slice()
    }
}
impl<T, const N: usize> std::ops::DerefMut for BoundedVec<T, N> {
    fn deref_mut(&mut self) -> &mut [T] {
        self.0.as_mut_slice()
    }
}
impl<'a, T, const N: usize> IntoIterator for &'a BoundedVec<T, N> {
    type Item = &'a T;
    type IntoIter = std::slice::Iter<'a, T>;
    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}
impl<T, const N: usize> IntoIterator for BoundedVec<T, N> {
    type Item = T;
    type IntoIter = std::vec::IntoIter<T>;
    fn into_iter(self) -> Self::IntoIter {
        self.0.into_iter()
    }
}
impl<T, const N: usize, const M: usize> TryFrom<BoundedVec<T, N>> for [T; M] {
    type Error = Vec<T>;
    fn try_from(value: BoundedVec<T, N>) -> Result<Self, Self::Error> {
        value.0.try_into()
    }
}
impl<T: WorthBinaryValue, const N: usize> WorthBinaryValue for BoundedVec<T, N> {
    const FINGERPRINT: TypeFingerprint =
        bounded(TypeFingerprint::__derived_new("worth.bounded_vec", 1), N)
            .__derived_field("item", T::FINGERPRINT);
    const MIN_WIRE_BYTES: usize = 4;
    fn encode(&self, out: &mut ColumnWriter) -> Result<(), worth_value::Error> {
        out.write(&self.0)
    }
    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, worth_value::Error> {
        input
            .read_bounded_list(N, "BoundedVec", std::convert::identity)
            .map(Self)
    }
}
macro_rules! atomic_field {
    () => {
        const SHAPE: FieldShape = FieldShape::atomic();
        const IDENTITY: TypeFingerprint = Self::FINGERPRINT;
        fn to_value(self) -> Result<Value, Error> {
            super::encode_atomic(&self)
        }
        fn from_value(value: &Value) -> Result<Self, Error> {
            super::decode_atomic(value)
        }
    };
}

impl FieldType for i128 {
    atomic_field!();
}
impl FieldType for u128 {
    atomic_field!();
}
impl<T: WorthBinaryValue + super::__DerivedFieldMarker, const N: usize> FieldType
    for BoundedVec<T, N>
{
    atomic_field!();
}
impl<T: WorthBinaryValue + super::__DerivedFieldMarker, const N: usize> FieldType for [T; N] {
    atomic_field!();
}
