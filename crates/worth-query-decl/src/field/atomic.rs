//! Shared representation of fingerprinted, atomic fields.

use worth_value::{
    decode_evolved, encode_column, DecodeBudget, Value, ValueKind, WorthBinaryValue,
};

use crate::Error;

macro_rules! atomic_codec {
    () => {
        const IDENTITY: worth_value::TypeFingerprint = Self::FINGERPRINT;

        fn to_value(self) -> Result<worth_value::Value, crate::Error> {
            crate::field::encode_atomic(&self)
        }

        fn from_value(value: &worth_value::Value) -> Result<Self, crate::Error> {
            crate::field::decode_atomic(value)
        }
    };
}
pub(crate) use atomic_codec;

/// The field value of an atomic [`WorthBinaryValue`]: its fingerprinted
/// column bytes.
pub fn encode_atomic<T: WorthBinaryValue>(value: &T) -> Result<Value, Error> {
    let bytes = encode_column(value)?.into_vec();
    Ok(Value::Bytes(worth_value::RawBytes::try_new(bytes)?))
}

/// Decodes an atomic field value, refusing bytes another type wrote even
/// when their layout is identical; an evolving type's earlier layouts are
/// admitted as [`decode_evolved`](worth_value::decode_evolved) admits them.
pub fn decode_atomic<T: WorthBinaryValue>(value: &Value) -> Result<T, Error> {
    let Value::Bytes(bytes) = value else {
        return Err(kind_mismatch(ValueKind::Bytes, value));
    };
    Ok(decode_evolved(bytes.as_bytes(), DecodeBudget::STORED)?)
}

/// The refusal for a value of the wrong kind; the field is named by the
/// caller that knows it.
pub(crate) fn kind_mismatch(expected: ValueKind, found: &Value) -> Error {
    Error::FieldKind {
        field: String::new(),
        expected,
        found: found.kind(),
    }
}
