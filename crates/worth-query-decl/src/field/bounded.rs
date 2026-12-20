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

use super::{__DerivedFieldMarker, kind_mismatch, FieldShape, FieldType};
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
    const REFERENCES: crate::References = crate::References::None;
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

impl<const N: usize> __DerivedFieldMarker for BoundedString<N> {}
impl<const N: usize> FieldType for BoundedString<N> {
    const REFERENCE_CONTENT: crate::References = crate::References::None;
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
pub struct InlineBytes<const N: usize>(worth_value::InlineBytes);

impl<const N: usize> InlineBytes<N> {
    pub const MAX_BYTES: usize = N;

    pub fn new(bytes: impl Into<Vec<u8>>) -> Result<Self, Error> {
        Ok(Self::bounded(worth_value::InlineBytes::try_new(
            bytes.into(),
        )?)?)
    }

    pub fn as_bytes(&self) -> &[u8] {
        self.0.as_bytes()
    }

    pub fn to_vec(&self) -> Vec<u8> {
        self.0.to_vec()
    }

    fn bounded(bytes: worth_value::InlineBytes) -> Result<Self, worth_value::Error> {
        admit(bytes.len(), N)?;
        Ok(Self(bytes))
    }
}

impl<const N: usize> WorthBinaryValue for InlineBytes<N> {
    const REFERENCES: crate::References = crate::References::None;
    const FINGERPRINT: TypeFingerprint =
        bounded(TypeFingerprint::__derived_new("worth.inline_bytes", 1), N);
    const MIN_WIRE_BYTES: usize = worth_value::InlineBytes::MIN_WIRE_BYTES;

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

impl<const N: usize> __DerivedFieldMarker for InlineBytes<N> {}
impl<const N: usize> FieldType for InlineBytes<N> {
    const REFERENCE_CONTENT: crate::References = crate::References::None;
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
