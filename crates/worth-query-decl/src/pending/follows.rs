//! The emitted key's codec is the one split rule for an emitted table.
use super::EmittedEntity;
use crate::decl::{NameField, NamedRef, WorthNamingScheme};
use crate::field::{__DerivedFieldMarker, FieldType};
use crate::naming::{NamingSchemeDecl, WorthNameRole};
use crate::Error;
use worth_value::{ColumnReader, ColumnWriter, TypeFingerprint, Value, WorthBinaryValue};

#[derive(Clone, Copy, Eq, PartialEq)]
pub struct KeyRole;
impl WorthNameRole for KeyRole {
    const NAMESPACE: &'static str = "worth.emitted";
    const ROLES: &'static [(u16, &'static str)] = &[(1, "key")];
    fn tag(self) -> u16 {
        1
    }
    fn from_tag(tag: u16) -> Option<Self> {
        (tag == 1).then_some(Self)
    }
}

pub struct EmittedNames<E>(std::marker::PhantomData<fn() -> E>);
impl<E: EmittedEntity> WorthNamingScheme for EmittedNames<E> {
    type Target = E;
    type Role = KeyRole;
    const SCHEME: NamingSchemeDecl = E::NAMES;
}

/// An opaque selection of an emitted row. Store it in a `#[worth(follows)]`
/// field. A snapshot resolves it under the reader's disclosure fence.
pub struct Ref<E: EmittedEntity>(NamedRef<EmittedNames<E>>);

impl<E: EmittedEntity> Copy for Ref<E> {}
impl<E: EmittedEntity> Clone for Ref<E> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<E: EmittedEntity> PartialEq for Ref<E> {
    fn eq(&self, other: &Self) -> bool {
        self.0 == other.0
    }
}
impl<E: EmittedEntity> Eq for Ref<E> {}
impl<E: EmittedEntity> std::fmt::Debug for Ref<E> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(E::ROW_NAME)
    }
}
impl<E: EmittedEntity> WorthBinaryValue for Ref<E> {
    const FINGERPRINT: TypeFingerprint = Self::IDENTITY;
    const MIN_WIRE_BYTES: usize = NamedRef::<EmittedNames<E>>::MIN_WIRE_BYTES;
    fn encode(&self, out: &mut ColumnWriter) -> Result<(), worth_value::Error> {
        self.0.encode(out)
    }
    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, worth_value::Error> {
        NamedRef::decode(input).map(Self)
    }
}
impl<E: EmittedEntity> __DerivedFieldMarker for Ref<E> {
    type Storage = crate::field::__DerivedSlot;
    const CONTENT: crate::field::__DerivedLayout = NamedRef::<EmittedNames<E>>::CONTENT;
}
impl<E: EmittedEntity> FieldType for Ref<E> {
    const SHAPE: crate::field::FieldShape = NamedRef::<EmittedNames<E>>::SHAPE;
    const IDENTITY: TypeFingerprint = NamedRef::<EmittedNames<E>>::IDENTITY;
    fn to_value(self) -> Result<Value, Error> {
        self.0.to_value()
    }
    fn from_value(value: &Value) -> Result<Self, Error> {
        NamedRef::from_value(value).map(Self)
    }
}
impl<E: EmittedEntity> crate::decl::Name for Ref<E> {}
impl<E: EmittedEntity> NameField for Ref<E> {
    type Scheme = EmittedNames<E>;
    type Standing = crate::NameStanding;
}
