//! The emitted key's codec is the one split rule for an emitted table.
use super::EmittedEntity;
use crate::decl::{NameField, NamedRef, WorthNamingScheme};
use crate::field::{__DerivedFieldMarker, FieldType};
use crate::naming::{NamingSchemeDecl, WorthNameRole};
use crate::{EntityRef, Error};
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
/// field, optionally wrapped in `Option`. A disclosed empty field resolves to
/// `None`. An undisclosed optional field resolves to `Some(Followed::Withheld)`.
pub struct FollowRef<E: EmittedEntity>(NamedRef<EmittedNames<E>>);

impl<E: EmittedEntity> Copy for FollowRef<E> {}
impl<E: EmittedEntity> Clone for FollowRef<E> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<E: EmittedEntity> PartialEq for FollowRef<E> {
    fn eq(&self, other: &Self) -> bool {
        self.0 == other.0
    }
}
impl<E: EmittedEntity> Eq for FollowRef<E> {}
impl<E: EmittedEntity> std::fmt::Debug for FollowRef<E> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(E::ROW_NAME)
    }
}
impl<E: EmittedEntity> WorthBinaryValue for FollowRef<E> {
    const FINGERPRINT: TypeFingerprint = Self::IDENTITY;
    const MIN_WIRE_BYTES: usize = NamedRef::<EmittedNames<E>>::MIN_WIRE_BYTES;
    fn encode(&self, out: &mut ColumnWriter) -> Result<(), worth_value::Error> {
        self.0.encode(out)
    }
    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, worth_value::Error> {
        NamedRef::decode(input).map(Self)
    }
}
impl<E: EmittedEntity> __DerivedFieldMarker for FollowRef<E> {
    type Storage = crate::field::__DerivedSlot;
    const CONTENT: crate::field::__DerivedLayout = NamedRef::<EmittedNames<E>>::CONTENT;
}
impl<E: EmittedEntity> FieldType for FollowRef<E> {
    const SHAPE: crate::field::FieldShape = NamedRef::<EmittedNames<E>>::SHAPE;
    const IDENTITY: TypeFingerprint = NamedRef::<EmittedNames<E>>::IDENTITY;
    fn to_value(self) -> Result<Value, Error> {
        self.0.to_value()
    }
    fn from_value(value: &Value) -> Result<Self, Error> {
        NamedRef::from_value(value).map(Self)
    }
}
impl<E: EmittedEntity> crate::decl::Name for FollowRef<E> {}
impl<E: EmittedEntity> NameField for FollowRef<E> {
    type Scheme = EmittedNames<E>;
    type Standing = crate::NameStanding;
}

impl<E: EmittedEntity> crate::decl::Name for Option<FollowRef<E>> {}
impl<E: EmittedEntity> NameField for Option<FollowRef<E>> {
    type Scheme = EmittedNames<E>;
    type Standing = Option<crate::NameStanding>;
}

/// The selection determines both the emitted table and whether a disclosed
/// empty slot is an answer. A withheld selection is never an empty slot.
#[diagnostic::on_unimplemented(
    message = "a followed field requires FollowRef<T> or Option<FollowRef<T>>"
)]
// v2-guard: law-trait
pub trait FollowField:
    'static + NameField<Scheme: WorthNamingScheme<Target = Self::Target>>
{
    type Target: EmittedEntity;
    type Observation: From<Followed<EntityRef<Self::Target>>>;
    #[doc(hidden)]
    const EMPTY: Self::Observation;
}

impl<E: EmittedEntity> FollowField for FollowRef<E> {
    type Target = E;
    type Observation = Followed<EntityRef<E>>;
    // A required selection has no disclosable empty state.
    const EMPTY: Self::Observation = Followed::Withheld;
}

impl<E: EmittedEntity> FollowField for Option<FollowRef<E>> {
    type Target = E;
    type Observation = Option<Followed<EntityRef<E>>>;
    const EMPTY: Self::Observation = None;
}

/// An exact disclosed resolution, an explicit choice, or no disclosable answer.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Followed<T> {
    Live(T),
    Broken { candidates: Vec<T> },
    Retired,
    Withheld,
}

impl<T: worth_value::WorthBinaryValue> worth_value::WorthBinaryValue for Followed<T> {
    const FINGERPRINT: worth_value::TypeFingerprint =
        worth_value::TypeFingerprint::__derived_new("worth.followed", 1)
            .__derived_variant(0, "Live")
            .__derived_field("0", T::FINGERPRINT)
            .__derived_variant(1, "Broken")
            .__derived_field("candidates", Vec::<T>::FINGERPRINT)
            .__derived_variant(2, "Retired")
            .__derived_variant(3, "Withheld");
    const MIN_WIRE_BYTES: usize = 1;

    fn encode(&self, out: &mut worth_value::ColumnWriter) -> Result<(), worth_value::Error> {
        match self {
            Self::Live(value) => {
                out.write_tag_u8(0);
                out.write(value)?;
            }
            Self::Broken { candidates } => {
                out.write_tag_u8(1);
                out.write(candidates)?;
            }
            Self::Retired => out.write_tag_u8(2),
            Self::Withheld => out.write_tag_u8(3),
        }
        Ok(())
    }

    fn decode(input: &mut worth_value::ColumnReader<'_>) -> Result<Self, worth_value::Error> {
        match input.read_tag_u8()? {
            0 => Ok(Self::Live(input.read()?)),
            1 => Ok(Self::Broken {
                candidates: input.read()?,
            }),
            2 => Ok(Self::Retired),
            3 => Ok(Self::Withheld),
            tag => Err(worth_value::Error::UnknownTag { tag: tag.into() }),
        }
    }
}
