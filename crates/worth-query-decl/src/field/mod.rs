//! Declarable field types: how each Rust type is stored, merged, disclosed
//! and indexed.

mod admission;
pub use admission::{
    __DerivedFallback, __DerivedFieldMarker, __DerivedKind, __DerivedLayout, __DerivedProbe,
    __DerivedSlot, __DerivedValue, AdmittedIn, Ordinary, Profile, StoredField, Structural,
};
mod atomic;
mod binary32;
mod blob;
mod bounded;
mod collections;
mod delta;
mod formula;
mod scalar_support;
mod scalars;
pub(crate) use atomic::{atomic_codec, kind_mismatch};
pub use atomic::{decode_atomic, encode_atomic};
pub(crate) use scalar_support::StructVisitor;
pub use scalar_support::{__ScalarBacking, __ScalarCheck, __SingleWorthRole};
pub use scalars::{NameStanding, SecretSlot};
mod spatial;

pub use blob::{BlobField, BlobSlot};
pub use bounded::{BoundedString, BoundedVec, InlineBytes, Label};
pub use collections::{ElementKeys, MultikeyField, SetMembers};
pub use delta::{Counter, DeltaSum, Summand};
pub use formula::FormulaField;
pub use spatial::SpatialBox;

use worth_authz::{AbilityId, FieldPolicy};
use worth_value::{MergeLaw, TypeFingerprint, Value, ValueKind, WorthBinaryValue};

use crate::Error;

pub(crate) const fn reference_identity(target: &'static str) -> TypeFingerprint {
    TypeFingerprint::__derived_new("worth.entity_ref", 1)
        .__derived_field(target, worth_id::EntityId::FINGERPRINT)
}

const KEY: u8 = 1;
const TEXT: u8 = 2;
const MULTIKEY: u8 = 4;
const KEY_DOMAIN: u8 = 8;

/// The storage, merge, disclosure and indexing shape of a field type.
///
/// Every [`FieldType`] states one, and every declaration copies it, so the
/// schema descriptor, the disclosure shape and index validation all read the
/// same facts.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FieldShape {
    kind: ValueKind,
    optional: bool,
    merge: MergeLaw,
    policy: FieldPolicy,
    target: Option<&'static str>,
    caps: u8,
    spatial: u8,
    /// For a manual field: the expression over `base`, `ours` and
    /// `theirs` that must hold for a source change to escalate.
    when: Option<&'static str>,
    /// For a manual field: the domain ability resolving it needs.
    resolver: Option<AbilityId>,
    /// An opaque payload field's payload type.
    pub(crate) opaque: Option<TypeFingerprint>,
    /// Nominal key identity for nominal `KeyDomain` types.
    key_identity: Option<TypeFingerprint>,
}

impl FieldShape {
    /// A required, three-way merged, openly disclosed value of `kind`.
    pub const fn stored(kind: ValueKind) -> Self {
        Self {
            kind,
            optional: false,
            merge: MergeLaw::ThreeWay,
            policy: FieldPolicy::Open,
            target: None,
            caps: 0,
            spatial: 0,
            when: None,
            resolver: None,
            opaque: None,
            key_identity: None,
        }
    }

    /// An atomic [`WorthBinaryValue`] held as its fingerprinted column bytes.
    pub const fn atomic() -> Self {
        Self::stored(ValueKind::Bytes)
    }

    /// Holds values of `identity`, recording an opaque payload type's layout
    /// and a nominal key domain's type identity.
    pub const fn holding(self, identity: TypeFingerprint) -> Self {
        let opaque = match identity.opaque_max_bytes() {
            Some(_) => Some(identity),
            None => self.opaque,
        };
        let key_identity = if self.caps & KEY_DOMAIN != 0 {
            Some(identity)
        } else {
            self.key_identity
        };
        Self {
            opaque,
            key_identity,
            ..self
        }
    }

    /// Encodes as an ordered index key.
    pub const fn keyed(self) -> Self {
        Self {
            caps: self.caps | KEY,
            ..self
        }
    }

    /// Admitted as an ordered, interval, or spatial-partition index key.
    pub const fn key_domain(self) -> Self {
        Self {
            caps: self.caps | KEY_DOMAIN,
            ..self
        }
    }

    /// Text a BM25 index can tokenize.
    pub const fn text(self) -> Self {
        Self {
            caps: self.caps | TEXT,
            ..self
        }
    }

    /// A collection whose elements are each an ordered index key.
    pub const fn multikey(self) -> Self {
        Self {
            caps: self.caps | MULTIKEY,
            ..self
        }
    }

    /// A box of `dimensions` axes a spatial index can place.
    pub const fn spatial(self, dimensions: u8) -> Self {
        Self {
            spatial: dimensions,
            ..self
        }
    }

    pub const fn optional(self) -> Self {
        Self {
            optional: true,
            ..self
        }
    }

    pub const fn merged(self, merge: MergeLaw) -> Self {
        Self { merge, ..self }
    }

    /// Never merged automatically: every change a merge's source brings
    /// to the field escalates to an explicit resolution.
    pub const fn manual(self) -> Self {
        self.merged(MergeLaw::Manual)
    }

    /// Manual only when `expression`, a boolean over the field's `base`,
    /// `ours` (target) and `theirs` (source) values, holds; otherwise it
    /// merges three-way. Admitted when the program assembles.
    pub const fn manual_when(self, expression: &'static str) -> Self {
        Self {
            merge: MergeLaw::Manual,
            when: Some(expression),
            ..self
        }
    }

    /// Resolving the field's escalation needs the domain ability in slot
    /// `ability` on the row.
    pub const fn resolved_by(self, ability: AbilityId) -> Self {
        Self {
            merge: MergeLaw::Manual,
            resolver: Some(ability),
            ..self
        }
    }

    /// The expression a manual field escalates under, when conditional.
    pub const fn manual_condition(self) -> Option<&'static str> {
        self.when
    }

    /// The ability resolving a manual field's escalation needs.
    pub const fn resolution_ability(self) -> Option<AbilityId> {
        self.resolver
    }

    pub const fn disclosed(self, policy: FieldPolicy) -> Self {
        Self { policy, ..self }
    }

    /// A reference to rows of the entity named `entity`.
    pub const fn referencing(self, entity: &'static str) -> Self {
        Self {
            target: Some(entity),
            ..self
        }
    }

    pub const fn kind(self) -> ValueKind {
        self.kind
    }

    pub const fn is_optional(self) -> bool {
        self.optional
    }

    pub const fn merge(self) -> MergeLaw {
        self.merge
    }

    pub const fn policy(self) -> FieldPolicy {
        self.policy
    }

    /// Whether the field is a sealed secret, whatever its disclosure.
    pub const fn is_secret(self) -> bool {
        matches!(self.policy, FieldPolicy::Secret)
    }

    /// The entity a reference field points at.
    pub const fn target(self) -> Option<&'static str> {
        self.target
    }

    /// Whether two fields use the same key type. Orderability and disclosure
    /// are checked separately for each index.
    pub fn same_key_type(self, other: Self) -> bool {
        self.kind == other.kind
            && self.target == other.target
            && self.key_identity == other.key_identity
    }

    /// A probe compares ordered values of one kind, including the target of a reference.
    pub fn accepts_key(self, value: &Value) -> bool {
        self.kind == value.kind() && self.kind.is_ordered() && self.target.is_none_or(|name| {
            matches!(value, Value::Entity(id) if id.table() == worth_id::TableId::derive(name))
        })
    }

    pub const fn is_key(self) -> bool {
        self.caps & KEY != 0
    }

    pub const fn is_key_domain(self) -> bool {
        self.caps & KEY_DOMAIN != 0
    }

    pub const fn is_text(self) -> bool {
        self.caps & TEXT != 0
    }

    pub const fn is_multikey(self) -> bool {
        self.caps & MULTIKEY != 0
    }

    /// The axes of a spatial box field, if it is one.
    pub const fn spatial_dimensions(self) -> Option<u8> {
        match self.spatial {
            0 => None,
            dimensions => Some(dimensions),
        }
    }
}

/// A Rust type an authoritative field may hold.
///
/// Raw `f64`, `f32`, `String` and `Vec<u8>` are not field types: their
/// canonical, bounded replacements are [`worth_value::CanonicalF64`],
/// [`worth_value::CanonicalF32`], [`BoundedString`], and [`InlineBytes`] or
/// [`BlobField`].
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not a declarable field type",
    label = "not a field type",
    note = "use CanonicalF64 for f64, CanonicalF32 for f32, BoundedString<N> for String, InlineBytes<N> or BlobField<T> for Vec<u8>, or derive WorthBinaryValue for an atomic value"
)]
// v2-guard: law-trait
pub trait FieldType: Sized + __DerivedFieldMarker {
    /// True only for an explicitly tagged enum codec.
    const IS_ENUM: bool = false;
    /// A case field whose referenced answer must stand through publication.
    const ANSWER_REF: bool = false;
    const REFERENCE_TARGET: Option<std::any::TypeId> = None;
    const SHAPE: FieldShape;
    /// The Rust type's identity: distinct for every field type, including
    /// each bound `N`, entity target and payload type, so a [`FieldRef`]
    /// cannot read a declared field as another type of the same shape.
    ///
    /// [`FieldRef`]: crate::row::FieldRef
    const IDENTITY: TypeFingerprint;
    /// The kind a formula field evaluates to; `None` for every other type.
    const FORMULA: Option<ValueKind> = None;

    fn to_value(self) -> Result<Value, Error>;

    fn from_value(value: &Value) -> Result<Self, Error>;

    /// Fill an unwritten derived slot while building a row for insertion.
    /// Custom scalar types can supply a valid placeholder if they exclude zero.
    fn derived_placeholder() -> Result<Self, Error> {
        let zero = match Self::SHAPE.kind() {
            ValueKind::Int => Value::Int(0),
            ValueKind::UInt => Value::UInt(0),
            ValueKind::Bool => Value::Bool(false),
            ValueKind::Decimal => Value::decimal(worth_value::Decimal::ZERO),
            ValueKind::Float
            | ValueKind::BigInt
            | ValueKind::Text
            | ValueKind::Bytes
            | ValueKind::Date
            | ValueKind::Timestamp
            | ValueKind::Entity
            | ValueKind::Name
            | ValueKind::Blob
            | ValueKind::Secret
            | ValueKind::Stamp => {
                return Err(Error::invalid(
                    "derived field",
                    "a formula computes an integer, a decimal or a boolean",
                ));
            }
        };
        Self::from_value(&zero)
    }

    /// Reads one row slot; only optional types accept an absent value.
    fn read_slot(slot: Option<&Value>, field: &str) -> Result<Self, Error> {
        match slot {
            Some(value) => Self::from_value(value),
            None => Err(Error::MissingField {
                field: field.to_owned(),
            }),
        }
    }

    /// The slot a write stores; only optional types store an empty one.
    fn write_slot(self) -> Result<Option<Value>, Error> {
        self.to_value().map(Some)
    }

    /// The generated new-row placeholder is the absent authored slot.
    /// Keep any other value for settlement to refuse before placement.
    fn write_derived_slot(self) -> Result<Option<Value>, Error> {
        let supplied = self.write_slot()?;
        let absent = Self::derived_placeholder()?.write_slot()?;
        Ok(if supplied == absent { None } else { supplied })
    }
}

impl<T: FieldType> FieldType for Option<T> {
    const ANSWER_REF: bool = {
        assert!(
            !T::ANSWER_REF || !T::SHAPE.is_optional(),
            "a citation field must be AnswerRef<A> or Option<AnswerRef<A>>"
        );
        T::ANSWER_REF
    };
    const REFERENCE_TARGET: Option<std::any::TypeId> = if T::SHAPE.is_optional() {
        None
    } else {
        T::REFERENCE_TARGET
    };
    const SHAPE: FieldShape = T::SHAPE.optional();
    const IDENTITY: TypeFingerprint =
        TypeFingerprint::__derived_new("worth.option", 1).__derived_field("some", T::IDENTITY);

    fn to_value(self) -> Result<Value, Error> {
        match self {
            Some(value) => value.to_value(),
            None => Err(Error::invalid(
                "Option<T>",
                "an absent optional value is written as an empty slot, not a value",
            )),
        }
    }

    fn from_value(value: &Value) -> Result<Self, Error> {
        T::from_value(value).map(Some)
    }

    fn read_slot(slot: Option<&Value>, _field: &str) -> Result<Self, Error> {
        slot.map(T::from_value).transpose()
    }

    fn write_slot(self) -> Result<Option<Value>, Error> {
        self.map(T::to_value).transpose()
    }
}
