//! Set and map fields: atomic column values whose keys a multikey index can
//! post one by one.

use std::collections::{BTreeMap, BTreeSet};

use worth_value::{OrderedKey, TypeFingerprint, Value, WorthBinaryValue};

use super::{decode_atomic, encode_atomic, FieldShape, FieldType};
use crate::Error;

impl<T: FieldType + WorthBinaryValue + OrderedKey> FieldType for BTreeSet<T> {
    const SHAPE: FieldShape = FieldShape::atomic().multikey();
    const IDENTITY: TypeFingerprint = Self::FINGERPRINT;

    fn to_value(self) -> Result<Value, Error> {
        encode_atomic(&self)
    }

    fn from_value(value: &Value) -> Result<Self, Error> {
        decode_atomic(value)
    }
}

/// The map's keys are its index keys; its values ride along.
impl<K, V> FieldType for BTreeMap<K, V>
where
    K: FieldType + WorthBinaryValue + OrderedKey,
    V: FieldType + WorthBinaryValue,
{
    const SHAPE: FieldShape = FieldShape::atomic().multikey();
    const IDENTITY: TypeFingerprint = Self::FINGERPRINT;

    fn to_value(self) -> Result<Value, Error> {
        encode_atomic(&self)
    }

    fn from_value(value: &Value) -> Result<Self, Error> {
        decode_atomic(value)
    }
}
