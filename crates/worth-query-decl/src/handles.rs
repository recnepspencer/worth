//! Zero-cost nominal handles: an entity reference, a field, an index, a
//! derived signal or a relation is typed by what it names, so handles of
//! different tables, fields or value types never mix.

use std::cmp::Ordering;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::marker::PhantomData;

use worth_id::EntityId;
use worth_value::{
    ColumnReader, ColumnWriter, KeyReader, KeyWriter, OrderedKey, TypeFingerprint, Value,
    ValueKind, WorthBinaryValue,
};

use crate::field::{kind_mismatch, ElementKeys, FieldShape, FieldType, MultikeyField};
use crate::{Error, FieldDecl, WorthEntity, WorthIndex, WorthRelation, WorthRow};

/// A reference to one row of entity `E`. It is exactly an [`EntityId`] at
/// run time, and it is admitted only for ids of `E`'s table.
pub struct EntityRef<E> {
    id: EntityId,
    entity: PhantomData<fn() -> E>,
}

impl<E: WorthEntity> EntityRef<E> {
    /// Admits `id` as a row of `E`, refusing ids of any other table.
    pub fn new(id: EntityId) -> Result<Self, Error> {
        if id.table() != E::TABLE {
            return Err(Error::WrongTable {
                entity: E::NAME,
                expected: E::TABLE,
                found: id.table(),
            });
        }
        Ok(Self::admitted(id))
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
        write!(f, "EntityRef<{}>({:?})", E::NAME, self.id)
    }
}

fn admit_decoded<E: WorthEntity>(id: EntityId) -> Result<EntityRef<E>, worth_value::Error> {
    EntityRef::new(id).map_err(|_| worth_value::Error::NonCanonical {
        reason: "an entity reference names a row of another table",
    })
}

impl<E: WorthEntity> WorthBinaryValue for EntityRef<E> {
    const FINGERPRINT: TypeFingerprint =
        TypeFingerprint::new("worth.entity_ref", 1).field(E::NAME, EntityId::FINGERPRINT);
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

impl<E: WorthEntity> FieldType for EntityRef<E> {
    const SHAPE: FieldShape = FieldShape::stored(ValueKind::Entity)
        .keyed()
        .referencing(E::NAME);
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

/// Field `index` of row type `R`, holding a `T`. Each declared field gets
/// one as an associated constant (`Account::BALANCE`), so a field of one
/// table can never address another table's rows.
pub struct FieldRef<R, T> {
    index: u16,
    field: PhantomData<fn() -> (R, T)>,
}

impl<R: WorthRow, T: FieldType> FieldRef<R, T> {
    /// Refuses, at compile time when used in a constant, an index past `R`'s
    /// fields or a `T` other than the declared field's Rust type.
    pub const fn new(index: u16) -> Self {
        let declared = declared_field::<R>(index);
        assert!(
            declared.is_some(),
            "FieldRef index is past the row's declared fields"
        );
        assert!(
            matches!(declared, Some(field) if field.identity().wire_tag() == T::IDENTITY.wire_tag()),
            "FieldRef value type differs from the declared field type; use the generated field constant (e.g. `Account::BALANCE`)"
        );
        Self {
            index,
            field: PhantomData,
        }
    }

    pub const fn index(self) -> usize {
        widen_index(self.index)
    }

    /// The field's position as a declaration records it (an index key, a
    /// unique constraint), usable in constants.
    pub const fn position(self) -> u16 {
        self.index
    }

    pub const fn name(self) -> &'static str {
        // `new` refused an index past `R`'s fields, so the field exists.
        match declared_field::<R>(self.index) {
            Some(field) => field.name(),
            None => "",
        }
    }

    /// The untyped coordinate a declaration records (a memo footprint, an
    /// index key); reading still requires the typed handle.
    pub const fn id(self) -> FieldId {
        FieldId {
            row: R::NAME,
            index: self.index,
        }
    }
}

impl<R, T: MultikeyField> FieldRef<R, T> {
    /// How an `each` index over this collection field reads its element
    /// keys.
    pub const fn element_keys(self) -> ElementKeys {
        ElementKeys::of::<T>()
    }
}

impl<R, T> Clone for FieldRef<R, T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<R, T> Copy for FieldRef<R, T> {}

impl<R: WorthRow, T: FieldType> fmt::Debug for FieldRef<R, T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "FieldRef({}.{})", R::NAME, self.name())
    }
}

/// The declared coordinate of a field: its row's name and position.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct FieldId {
    row: &'static str,
    index: u16,
}

impl FieldId {
    pub const fn row(self) -> &'static str {
        self.row
    }

    pub const fn index(self) -> usize {
        widen_index(self.index)
    }
}

/// Field `index` of row type `R`, when `R` declares that many fields.
const fn declared_field<R: WorthRow>(index: u16) -> Option<&'static FieldDecl> {
    match R::FIELDS.split_at_checked(widen_index(index)) {
        Some((_, [field, ..])) => Some(field),
        Some((_, [])) | None => None,
    }
}

/// `index` as a `usize`, in a constant where `usize::from` cannot be
/// called: its two little-endian bytes become the low bytes of the wider
/// value, which is the same zero-extension.
const fn widen_index(index: u16) -> usize {
    let [low, high] = index.to_le_bytes();
    let mut bytes = [0u8; size_of::<usize>()];
    let [first, second, ..] = &mut bytes;
    (*first, *second) = (low, high);
    usize::from_le_bytes(bytes)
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

/// The settled output of a derived node, typed by its value.
pub struct SignalRef<T> {
    name: &'static str,
    output: PhantomData<fn() -> T>,
}

impl<T: WorthBinaryValue> SignalRef<T> {
    pub const fn new(name: &'static str) -> Self {
        Self {
            name,
            output: PhantomData,
        }
    }

    pub const fn name(self) -> &'static str {
        self.name
    }
}

impl<T> Clone for SignalRef<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for SignalRef<T> {}

impl<T> fmt::Debug for SignalRef<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "SignalRef({})", self.name)
    }
}
