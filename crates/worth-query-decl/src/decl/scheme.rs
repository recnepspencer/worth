//! Entity names, roles and split discriminators.
use crate::field::FieldType;
use crate::naming::{NamingSchemeDecl, WorthNameRole};
use crate::row::{FieldDecl, Posture, WorthRow};
use crate::{field::__DerivedFieldMarker, field::FieldShape, Error};
use worth_value::{PersistentNameId, TypeFingerprint, Value};

/// A naming scheme over rows of [`WorthNamingScheme::Target`]; derive it
/// with `#[derive(WorthNamingScheme)]`. The host checks its target and split roles.
// v2-guard: law-trait
pub trait WorthNamingScheme: 'static {
    /// The entity whose rows are named.
    type Target: WorthRow;
    type Role: WorthNameRole;
    const SCHEME: NamingSchemeDecl;
}

/// Scheme `Self` declares discriminator type `D` for at least one role.
/// The role value selects the exact rule at the call site.
// v2-guard: law-trait
pub trait SplitsWith<D>: WorthNamingScheme {}

/// A persistent entity name expected to belong to scheme `S`. The id
/// carries no authority. Settlement verifies the birth and scheme.
/// The referencing entity must own a disclosure class or belong to one.
///
/// ```
/// use worth_query_decl::advanced_naming::{WorthNameRole, WorthNamingScheme};
/// use worth_query_decl::{EntityRef, NameStanding, NamedRef, WorthEntity};
/// #[derive(WorthEntity)]
/// #[worth(name = "drawing.model")]
/// pub struct Model { pub revision: u64 }
/// #[derive(WorthEntity)]
/// #[worth(name = "drawing.face", disclosed_with = Model)]
/// pub struct Face { pub model: EntityRef<Model>, pub area: u64 }
/// #[derive(Clone, Copy, Eq, PartialEq, WorthNameRole)]
/// #[worth(name = "drawing.roles")]
/// #[repr(u16)]
/// pub enum Role { Side = 1 }
/// #[derive(WorthNamingScheme)]
/// #[worth(name = "drawing.faces", entity = Face, role = Role)]
/// pub struct Faces;
/// #[derive(WorthEntity)]
/// #[worth(name = "drawing.datum", disclosed_with = Model)]
/// pub struct Datum {
///     pub model: EntityRef<Model>,
///     #[worth(on_broken = ask, standing = state)]
///     pub target: NamedRef<Faces>,
///     pub state: NameStanding,
/// }
/// fn pick(model: EntityRef<Model>, target: NamedRef<Faces>) -> NewDatum {
///     NewDatum { model, target }
/// }
/// ```
pub struct NamedRef<S: WorthNamingScheme> {
    id: PersistentNameId,
    scheme: std::marker::PhantomData<fn() -> S>,
}

impl<S: WorthNamingScheme> NamedRef<S> {
    const fn decoded(id: PersistentNameId) -> Self {
        Self {
            id,
            scheme: std::marker::PhantomData,
        }
    }

    pub const fn id(self) -> PersistentNameId {
        self.id
    }
}

impl<S: WorthNamingScheme> Copy for NamedRef<S> {}
impl<S: WorthNamingScheme> Clone for NamedRef<S> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<S: WorthNamingScheme> PartialEq for NamedRef<S> {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}
impl<S: WorthNamingScheme> Eq for NamedRef<S> {}
impl<S: WorthNamingScheme> PartialOrd for NamedRef<S> {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}
impl<S: WorthNamingScheme> Ord for NamedRef<S> {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.id.cmp(&other.id)
    }
}
impl<S: WorthNamingScheme> worth_value::OrderedKey for NamedRef<S> {
    fn encode_key(&self, out: &mut worth_value::KeyWriter) {
        out.write(&self.id);
    }
    fn decode_key(input: &mut worth_value::KeyReader<'_>) -> Result<Self, worth_value::Error> {
        input.read().map(Self::decoded)
    }
}
impl<S: WorthNamingScheme> worth_value::WorthBinaryValue for NamedRef<S> {
    const FINGERPRINT: TypeFingerprint = <Self as FieldType>::IDENTITY;
    const MIN_WIRE_BYTES: usize = PersistentNameId::MIN_WIRE_BYTES;

    fn encode(&self, out: &mut worth_value::ColumnWriter) -> Result<(), worth_value::Error> {
        self.id.encode(out)
    }

    fn decode(input: &mut worth_value::ColumnReader<'_>) -> Result<Self, worth_value::Error> {
        PersistentNameId::decode(input).map(Self::decoded)
    }
}
impl<S: WorthNamingScheme> crate::probe::KeyDomain for NamedRef<S> {}
impl<S: WorthNamingScheme> std::fmt::Debug for NamedRef<S> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple(S::SCHEME.name()).field(&self.id).finish()
    }
}

impl<S: WorthNamingScheme> __DerivedFieldMarker for NamedRef<S> {
    type Storage = crate::field::__DerivedSlot;
    const CONTENT: crate::field::__DerivedLayout =
        crate::field::__DerivedLayout::new(worth_value::References::Names);
}
impl<S: WorthNamingScheme> FieldType for NamedRef<S> {
    const SHAPE: FieldShape = PersistentNameId::SHAPE.key_domain().holding(Self::IDENTITY);
    const IDENTITY: TypeFingerprint = TypeFingerprint::__derived_new("worth.named_ref", 1)
        .__derived_field(
            S::SCHEME.name(),
            TypeFingerprint::__derived_new(S::SCHEME.entity(), S::SCHEME.version()),
        );

    fn to_value(self) -> Result<Value, Error> {
        self.id.to_value()
    }
    fn from_value(value: &Value) -> Result<Self, Error> {
        PersistentNameId::from_value(value).map(Self::decoded)
    }
}

pub(crate) mod sealed {
    // v2-guard: law-trait
    pub trait Name {}
    impl<S: super::WorthNamingScheme> Name for super::NamedRef<S> {}
    impl<S: super::WorthNamingScheme> Name for Option<super::NamedRef<S>> {}
}

/// A pick and its derived standing have identical optionality.
#[diagnostic::on_unimplemented(
    message = "a named field requires FollowRef<E> or NamedRef<S>, optionally wrapped in Option"
)]
// v2-guard: law-trait
pub trait NameField: sealed::Name + FieldType {
    type Scheme: WorthNamingScheme;
    type Standing: FieldType;
}
impl<S: WorthNamingScheme> NameField for NamedRef<S> {
    type Scheme = S;
    type Standing = crate::NameStanding;
}
impl<S: WorthNamingScheme> NameField for Option<NamedRef<S>> {
    type Scheme = S;
    type Standing = Option<crate::NameStanding>;
}

impl FieldDecl {
    #[doc(hidden)]
    pub const fn named<T: NameField<Standing = U>, U: FieldType>(
        self,
        standing: usize,
        policy: crate::row::OnBroken,
        within: Option<usize>,
    ) -> Self {
        assert!(
            self.identity().identity_tag() == T::IDENTITY.identity_tag(),
            "a name must bind its own declared scheme"
        );
        assert!(
            !matches!(policy, crate::row::OnBroken::Clear) || T::SHAPE.is_optional(),
            "on_broken = clear requires an optional authored NamedRef"
        );
        self.classified(Posture::Named(standing, &T::Scheme::SCHEME, policy, within))
    }
}
