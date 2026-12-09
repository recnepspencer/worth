//! Set and map fields: atomic column values whose keys a multikey index can
//! post one by one.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use worth_value::{OrderedKey, TypeFingerprint, Value, WorthBinaryValue};

use super::{decode_atomic, encode_atomic, FieldShape, FieldType};
use crate::handles::FieldRef;
use crate::Error;

/// A collection field whose elements a multikey (`each`) index posts one
/// by one.
// v2-guard: law-trait
pub trait MultikeyField: FieldType {
    /// The keys one stored value posts: each element of a set, each key of
    /// a map.
    fn element_keys(value: &Value) -> Result<Vec<Value>, Error>;
}

impl<T: FieldType + WorthBinaryValue + OrderedKey> MultikeyField for BTreeSet<T> {
    fn element_keys(value: &Value) -> Result<Vec<Value>, Error> {
        let set: Self = decode_atomic(value)?;
        set.into_iter().map(T::to_value).collect()
    }
}

impl<K, V> MultikeyField for BTreeMap<K, V>
where
    K: FieldType + WorthBinaryValue + OrderedKey,
    V: FieldType + WorthBinaryValue,
{
    fn element_keys(value: &Value) -> Result<Vec<Value>, Error> {
        let map: Self = decode_atomic(value)?;
        map.into_keys().map(K::to_value).collect()
    }
}

/// How an `each` index reads the keys of its collection field, declared
/// with the field's type so the host posts typed elements.
#[derive(Clone, Copy)]
pub struct ElementKeys {
    identity: TypeFingerprint,
    keys: fn(&Value) -> Result<Vec<Value>, Error>,
}

impl ElementKeys {
    pub const fn of<T: MultikeyField>() -> Self {
        Self {
            identity: T::IDENTITY,
            keys: T::element_keys,
        }
    }

    /// The element keys of the collection field `field`.
    pub const fn of_field<R, T: MultikeyField>(_field: FieldRef<R, T>) -> Self {
        Self::of::<T>()
    }

    pub const fn identity(&self) -> TypeFingerprint {
        self.identity
    }

    pub fn keys(&self, value: &Value) -> Result<Vec<Value>, Error> {
        (self.keys)(value)
    }
}

impl PartialEq for ElementKeys {
    fn eq(&self, other: &Self) -> bool {
        self.identity == other.identity
    }
}

impl Eq for ElementKeys {}

impl fmt::Debug for ElementKeys {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ElementKeys")
            .field("identity", &self.identity)
            .finish()
    }
}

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
