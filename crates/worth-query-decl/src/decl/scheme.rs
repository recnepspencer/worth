//! Entity names, roles and split discriminators.
use crate::naming::{NamingSchemeDecl, WorthNameRole};
use crate::row::{FieldDecl, Posture, WorthRow};
use crate::{__DerivedFieldMarker, Error, FieldShape, FieldType};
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
/// use worth_query_decl::{EntityRef, NamedRef, NameStanding, PersistentNameId, WorthNameRole,
///     WorthNamingScheme, WorthSchema};
/// #[derive(WorthSchema)]
/// #[worth(entity = "drawing.model")]
/// pub struct Model { pub revision: u64 }
/// #[derive(WorthSchema)]
/// #[worth(entity = "drawing.face", disclosed_with = Model)]
/// pub struct Face { pub model: EntityRef<Model>, pub area: u64 }
/// #[derive(Clone, Copy, Eq, PartialEq, WorthNameRole)]
/// #[worth(namespace = "drawing.roles")]
/// #[repr(u16)]
/// pub enum Role { Side = 1 }
/// #[derive(WorthNamingScheme)]
/// #[worth(scheme = "drawing.faces", entity = Face, role = Role)]
/// pub struct Faces;
/// #[derive(WorthSchema)]
/// #[worth(entity = "drawing.datum", disclosed_with = Model)]
/// pub struct Datum {
///     pub model: EntityRef<Model>,
///     #[worth(named(standing = state))]
///     pub target: NamedRef<Faces>,
///     pub state: NameStanding,
/// }
/// fn pick(model: EntityRef<Model>, id: PersistentNameId) -> NewDatum {
///     NewDatum { model, target: NamedRef::new(id) }
/// }
/// # use worth_query_decl::{ProgramDecl, ProgramParts, WorthEntity};
/// # let parts = ProgramParts::new()
/// #     .entities(&[Model::ENTITY, Face::ENTITY, Datum::ENTITY])
/// #     .naming(&[Faces::SCHEME]);
/// # ProgramDecl::assemble("drawing", 1, &parts).unwrap();
/// ```
pub struct NamedRef<S: WorthNamingScheme> {
    id: PersistentNameId,
    scheme: std::marker::PhantomData<fn() -> S>,
}

impl<S: WorthNamingScheme> NamedRef<S> {
    pub const fn new(id: PersistentNameId) -> Self {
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
impl<S: WorthNamingScheme> std::fmt::Debug for NamedRef<S> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple(S::SCHEME.name()).field(&self.id).finish()
    }
}

impl<S: WorthNamingScheme> __DerivedFieldMarker for NamedRef<S> {
    type Storage = crate::__DerivedSlot;
    const CONTENT: crate::__DerivedLayout = crate::__DerivedLayout::new(crate::References::Names);
}
impl<S: WorthNamingScheme> FieldType for NamedRef<S> {
    const SHAPE: FieldShape = PersistentNameId::SHAPE;
    const IDENTITY: TypeFingerprint = TypeFingerprint::__derived_new("worth.named_ref", 1)
        .__derived_field(
            S::SCHEME.name(),
            TypeFingerprint::__derived_new(S::SCHEME.entity(), S::SCHEME.version()),
        );

    fn to_value(self) -> Result<Value, Error> {
        self.id.to_value()
    }
    fn from_value(value: &Value) -> Result<Self, Error> {
        PersistentNameId::from_value(value).map(Self::new)
    }
}

mod sealed {
    // v2-guard: law-trait
    pub trait Name {}
    impl Name for worth_value::PersistentNameId {}
    impl<S: super::WorthNamingScheme> Name for super::NamedRef<S> {}
}

/// Only persistent ids and scheme-typed names can supply a standing.
#[diagnostic::on_unimplemented(message = "a named field requires PersistentNameId or NamedRef<S>")]
// v2-guard: law-trait
pub trait NameField: sealed::Name + FieldType {
    const SCHEME: Option<&'static NamingSchemeDecl>;
}

impl NameField for PersistentNameId {
    const SCHEME: Option<&'static NamingSchemeDecl> = None;
}
impl<S: WorthNamingScheme> NameField for NamedRef<S> {
    const SCHEME: Option<&'static NamingSchemeDecl> = Some(&S::SCHEME);
}

impl FieldDecl {
    #[doc(hidden)]
    pub const fn named<T: NameField>(self, standing: usize) -> Self {
        assert!(
            self.identity().identity_tag() == T::IDENTITY.identity_tag(),
            "a name must bind its own declared scheme"
        );
        self.classified(Posture::Named(standing, T::SCHEME))
    }
}
