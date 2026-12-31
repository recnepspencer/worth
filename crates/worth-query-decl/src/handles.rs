//! Zero-cost nominal handles to declarations: an entity reference, an index
//! or a relation is typed by the declaration it names, so handles of
//! different tables, indexes or relations never mix. Field handles live with
//! the row shapes they address ([`crate::FieldRef`]).

use std::cmp::Ordering;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::marker::PhantomData;

use worth_id::{EntityId, ScopeKey};
use worth_value::{
    ColumnReader, ColumnWriter, KeyReader, KeyWriter, OrderedKey, TypeFingerprint, Value,
    ValueKind, WorthBinaryValue,
};

use crate::field::{__DerivedFieldMarker, kind_mismatch, FieldShape, FieldType};
use crate::{
    decl::IdentifiableRelation, Error, WorthEntity, WorthIndex, WorthQuestion, WorthRelation,
};

/// A reference to one row of entity `E`. It is exactly an [`EntityId`] at
/// run time, and it is admitted only for ids of `E`'s table.
pub struct EntityRef<E> {
    id: EntityId,
    entity: PhantomData<fn() -> E>,
}

/// One typed row is a whole question. Answer rows, external jobs and
/// display questions bind their subject this way.
impl<E: WorthEntity> WorthQuestion for EntityRef<E> {
    fn about(&self) -> Option<EntityId> {
        Some(self.id())
    }
}

impl<E: WorthEntity> EntityRef<E> {
    /// Admits `id` as a row of `E`, refusing ids of any other table.
    pub fn new(id: EntityId) -> Result<Self, Error> {
        if id.table() != E::ENTITY.table() {
            return Err(Error::WrongTable {
                entity: E::ROW_NAME,
                expected: E::ENTITY.table(),
                found: id.table(),
            });
        }
        Ok(Self::admitted(id))
    }

    /// The row of `E` that caller key `key` names in disclosure scope
    /// `scope`, where a host draft's `insert_keyed` inserts it. It is
    /// computed, never looked up: a reader reaches the row by its key with
    /// one point read, and the handle names no row until a writer inserts
    /// the key in that scope.
    pub fn keyed(scope: ScopeKey, key: &[u8]) -> Self {
        Self::admitted(EntityId::keyed(E::ENTITY.table(), scope, key))
    }

    /// The id, already checked against `E`'s table.
    pub(crate) const fn admitted(id: EntityId) -> Self {
        Self {
            id,
            entity: PhantomData,
        }
    }
}

impl<E> EntityRef<E> {
    pub const fn id(self) -> EntityId {
        self.id
    }
}

impl<E> From<EntityRef<E>> for EntityId {
    fn from(entity: EntityRef<E>) -> Self {
        entity.id()
    }
}

impl<E> Clone for EntityRef<E> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<E> Copy for EntityRef<E> {}

impl<E> PartialEq for EntityRef<E> {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

impl<E> Eq for EntityRef<E> {}

impl<E> PartialOrd for EntityRef<E> {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl<E> Ord for EntityRef<E> {
    fn cmp(&self, other: &Self) -> Ordering {
        self.id.cmp(&other.id)
    }
}

impl<E> Hash for EntityRef<E> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.id.hash(state);
    }
}

impl<E: WorthEntity> fmt::Debug for EntityRef<E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "EntityRef<{}>({:?})", E::ROW_NAME, self.id)
    }
}

/// One edge of identifiable relation `R`, minted when the edge is added:
/// exactly an [`EntityId`] of the relation's edge table at run time.
pub struct RelationId<R> {
    id: EntityId,
    relation: PhantomData<fn() -> R>,
}

impl<R: IdentifiableRelation> RelationId<R> {
    /// Admits `id` as an edge of `R`, refusing ids of any other table.
    pub fn new(id: EntityId) -> Result<Self, Error> {
        let expected = R::RELATION.table();
        if id.table() != expected {
            return Err(Error::WrongTable {
                entity: R::RELATION.name(),
                expected,
                found: id.table(),
            });
        }
        Ok(Self {
            id,
            relation: PhantomData,
        })
    }
}

impl<R> RelationId<R> {
    pub const fn id(self) -> EntityId {
        self.id
    }
}

impl<R> Clone for RelationId<R> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<R> Copy for RelationId<R> {}

impl<R> PartialEq for RelationId<R> {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

impl<R> Eq for RelationId<R> {}

impl<R: WorthRelation> fmt::Debug for RelationId<R> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "RelationId<{}>({:?})", R::RELATION.name(), self.id)
    }
}

fn admit_decoded<E: WorthEntity>(id: EntityId) -> Result<EntityRef<E>, worth_value::Error> {
    EntityRef::new(id).map_err(|_| worth_value::Error::NonCanonical {
        reason: "an entity reference names a row of another table",
    })
}

impl<E: WorthEntity> WorthBinaryValue for EntityRef<E> {
    const FINGERPRINT: TypeFingerprint = crate::field::reference_identity(E::ROW_NAME);
    const MIN_WIRE_BYTES: usize = EntityId::MIN_WIRE_BYTES;

    fn encode(&self, out: &mut ColumnWriter) -> Result<(), worth_value::Error> {
        out.write(&self.id)
    }

    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, worth_value::Error> {
        admit_decoded(input.read()?)
    }
}

impl<E: WorthEntity> OrderedKey for EntityRef<E> {
    fn encode_key(&self, out: &mut KeyWriter) {
        out.write(&self.id);
    }

    fn decode_key(input: &mut KeyReader<'_>) -> Result<Self, worth_value::Error> {
        admit_decoded(input.read()?)
    }
}

impl<E> __DerivedFieldMarker for EntityRef<E> {
    type Storage = crate::field::__DerivedSlot;
    const CONTENT: crate::field::__DerivedLayout =
        crate::field::__DerivedLayout::new(worth_value::References::Entities);
}
impl<E: WorthEntity> FieldType for EntityRef<E> {
    const REFERENCE_TARGET: Option<std::any::TypeId> = Some(std::any::TypeId::of::<E>());
    const SHAPE: FieldShape = FieldShape::stored(ValueKind::Entity)
        .keyed()
        .referencing(E::ROW_NAME);
    const IDENTITY: TypeFingerprint = Self::FINGERPRINT;

    fn to_value(self) -> Result<Value, Error> {
        Ok(Value::Entity(self.id))
    }

    fn from_value(value: &Value) -> Result<Self, Error> {
        let Value::Entity(id) = value else {
            return Err(kind_mismatch(ValueKind::Entity, value));
        };
        Self::new(*id)
    }
}

/// A principal's id held in a field: who submitted, reviewed or owns a
/// row, as the row's own data, disclosed by the field's policy like any
/// other. A [`WorthGate`](crate::WorthGate) compares it with the
/// [`Landing::actor`](crate::Landing::actor) moving the ref, so a rule
/// such as "an approver is not the submitter" never reads a commit log.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct Principal(EntityId);

impl Principal {
    /// The principal with id `id`, as a session's `principal()` gives it.
    pub const fn new(id: EntityId) -> Self {
        Self(id)
    }

    pub const fn id(self) -> EntityId {
        self.0
    }
}

impl WorthBinaryValue for Principal {
    const FINGERPRINT: TypeFingerprint = TypeFingerprint::__derived_new("worth.principal", 1)
        .__derived_field("id", EntityId::FINGERPRINT);
    const MIN_WIRE_BYTES: usize = EntityId::MIN_WIRE_BYTES;

    fn encode(&self, out: &mut ColumnWriter) -> Result<(), worth_value::Error> {
        out.write(&self.0)
    }

    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, worth_value::Error> {
        Ok(Self(input.read()?))
    }
}

impl OrderedKey for Principal {
    fn encode_key(&self, out: &mut KeyWriter) {
        out.write(&self.0);
    }

    fn decode_key(input: &mut KeyReader<'_>) -> Result<Self, worth_value::Error> {
        Ok(Self(input.read()?))
    }
}

impl __DerivedFieldMarker for Principal {
    type Storage = crate::field::Ordinary;
    const CONTENT: crate::field::__DerivedLayout =
        crate::field::__DerivedLayout::new(worth_value::References::None);
}
impl FieldType for Principal {
    const SHAPE: FieldShape = FieldShape::stored(ValueKind::Entity).keyed();
    const IDENTITY: TypeFingerprint = Self::FINGERPRINT;

    fn to_value(self) -> Result<Value, Error> {
        Ok(Value::Entity(self.0))
    }

    fn from_value(value: &Value) -> Result<Self, Error> {
        let Value::Entity(id) = value else {
            return Err(kind_mismatch(ValueKind::Entity, value));
        };
        Ok(Self(*id))
    }
}

/// Generates the zero-sized handle types, which name a declaration by type.
macro_rules! zero_sized_handle {
    ($($(#[$doc:meta])* $name:ident<$param:ident: $bound:ident> => $const:ident;)*) => {$(
        $(#[$doc])*
        pub struct $name<$param>(PhantomData<fn() -> $param>);

        impl<$param: $bound> $name<$param> {
            pub const fn new() -> Self {
                Self(PhantomData)
            }

            pub const fn name(self) -> &'static str {
                $param::$const.name()
            }
        }

        impl<$param: $bound> Default for $name<$param> {
            fn default() -> Self {
                Self::new()
            }
        }

        impl<$param> Clone for $name<$param> {
            fn clone(&self) -> Self {
                *self
            }
        }

        impl<$param> Copy for $name<$param> {}

        impl<$param: $bound> fmt::Debug for $name<$param> {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "{}({})", stringify!($name), self.name())
            }
        }
    )*};
}

zero_sized_handle! {
    /// The declared index `I`.
    IndexRef<I: WorthIndex> => INDEX;
    /// The declared relation `R`.
    RelationRef<R: WorthRelation> => RELATION;
}

impl crate::row::FieldDecl {
    #[doc(hidden)]
    pub const fn within<T: crate::decl::NameField, Link: FieldType>(index: usize) -> usize
    where
        <T::Scheme as crate::WorthNamingScheme>::Target: crate::decl::ClassChild,
    {
        type Owner<S> = <<S as crate::WorthNamingScheme>::Target as crate::decl::ClassChild>::Owner;
        assert!(
            Link::IDENTITY.identity_tag()
                == crate::EntityRef::<Owner<T::Scheme>>::IDENTITY.identity_tag(),
            "within requires a mandatory EntityRef to the naming target's disclosure owner"
        );
        index
    }
}
