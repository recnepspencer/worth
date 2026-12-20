//! Set and map fields: atomic column values whose keys a multikey index can
//! post one by one.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use worth_value::{OrderedKey, TypeFingerprint, Value, ValueKind, WorthBinaryValue};

use super::{__DerivedFieldMarker, decode_atomic, encode_atomic, FieldShape, FieldType};
use crate::Error;

/// A collection field whose elements a multikey (`each`) index posts one
/// by one.
// v2-guard: law-trait
pub trait MultikeyField: FieldType {
    const KEY: FieldShape;
    /// The keys one stored value posts: each element of a set, each key of
    /// a map.
    fn element_keys(value: &Value) -> Result<Vec<Value>, Error>;
}

impl<T: FieldType + WorthBinaryValue + OrderedKey> MultikeyField for BTreeSet<T> {
    const KEY: FieldShape = T::SHAPE;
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
    const KEY: FieldShape = K::SHAPE;
    fn element_keys(value: &Value) -> Result<Vec<Value>, Error> {
        let map: Self = decode_atomic(value)?;
        map.into_keys().map(K::to_value).collect()
    }
}

/// A set field an additive-set merge keeps member by member: stored as its
/// members, rebuilt from them on read.
// v2-guard: law-trait
pub trait SetField: MultikeyField {
    /// The kind of value each member is stored as.
    const MEMBER: ValueKind;

    /// The set holding exactly `members`.
    fn from_members(members: &[Value]) -> Result<Value, Error>;
}

impl<T: FieldType + WorthBinaryValue + OrderedKey> SetField for BTreeSet<T> {
    const MEMBER: ValueKind = T::SHAPE.kind();

    fn from_members(members: &[Value]) -> Result<Value, Error> {
        let set: Self = (members.iter())
            .map(T::from_value)
            .collect::<Result<_, _>>()?;
        encode_atomic(&set)
    }
}

/// How an additive-set field splits into its members and is rebuilt from
/// them, declared with the field's type.
#[derive(Clone, Copy)]
pub struct SetMembers {
    identity: TypeFingerprint,
    member: ValueKind,
    members: fn(&Value) -> Result<Vec<Value>, Error>,
    rebuild: fn(&[Value]) -> Result<Value, Error>,
}

impl SetMembers {
    pub const fn of<T: SetField>() -> Self {
        Self {
            identity: T::IDENTITY,
            member: T::MEMBER,
            members: T::element_keys,
            rebuild: T::from_members,
        }
    }

    /// The kind of value each member is stored as.
    pub const fn member(&self) -> ValueKind {
        self.member
    }

    /// The members of a stored set value.
    pub fn members(&self, value: &Value) -> Result<Vec<Value>, Error> {
        (self.members)(value)
    }

    /// The set value holding `members`.
    pub fn rebuild(&self, members: &[Value]) -> Result<Value, Error> {
        (self.rebuild)(members)
    }
}

impl PartialEq for SetMembers {
    fn eq(&self, other: &Self) -> bool {
        self.identity == other.identity
    }
}

impl Eq for SetMembers {}

impl fmt::Debug for SetMembers {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        (f.debug_struct("SetMembers"))
            .field("identity", &self.identity)
            .finish()
    }
}

/// How an `each` index reads the keys of its collection field, declared
/// with the field's type so the host posts typed elements.
#[derive(Clone, Copy)]
pub struct ElementKeys {
    shape: FieldShape,
    identity: TypeFingerprint,
    keys: fn(&Value) -> Result<Vec<Value>, Error>,
}

impl ElementKeys {
    pub const fn of<T: MultikeyField>() -> Self {
        Self {
            identity: T::IDENTITY,
            shape: T::KEY,
            keys: T::element_keys,
        }
    }

    pub const fn identity(&self) -> TypeFingerprint {
        self.identity
    }

    pub const fn shape(&self) -> FieldShape {
        self.shape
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

impl<T> __DerivedFieldMarker for BTreeSet<T> {}
impl<T: FieldType + WorthBinaryValue + OrderedKey> FieldType for BTreeSet<T> {
    const REFERENCE_CONTENT: crate::References = Self::REFERENCES;
    const SHAPE: FieldShape = FieldShape::atomic().multikey();
    const IDENTITY: TypeFingerprint = Self::FINGERPRINT;

    fn to_value(self) -> Result<Value, Error> {
        encode_atomic(&self)
    }

    fn from_value(value: &Value) -> Result<Self, Error> {
        decode_atomic(value)
    }
}

impl<K, V> __DerivedFieldMarker for BTreeMap<K, V> {}
/// The map's keys are its index keys; its values ride along.
impl<K, V> FieldType for BTreeMap<K, V>
where
    K: FieldType + WorthBinaryValue + OrderedKey,
    V: FieldType + WorthBinaryValue,
{
    const REFERENCE_CONTENT: crate::References = Self::REFERENCES;
    const SHAPE: FieldShape = FieldShape::atomic().multikey();
    const IDENTITY: TypeFingerprint = Self::FINGERPRINT;

    fn to_value(self) -> Result<Value, Error> {
        encode_atomic(&self)
    }

    fn from_value(value: &Value) -> Result<Self, Error> {
        decode_atomic(value)
    }
}
