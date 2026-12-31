//! Typed authorization builders over declared relations and fields.

use worth_authz::{Comparison, PurposeId, Rights};
use worth_id::{derive, Domain, SchemaAspectId, Stamp};
use worth_value::{BigInt, CanonicalF64, CivilDate, Decimal, PersistentNameId, Timestamp, Value};

use crate::decl::{WorthEntity, WorthRelation};
use crate::field::{BoundedString, FieldType, InlineBytes, Label};
use crate::handles::{EntityRef, Principal};
use crate::row::{FieldDecl, FieldRef};

/// The deterministic aspect identity of field `field` on entity or relation `owner`.
pub fn field_aspect_id(owner: &str, field: &FieldDecl) -> SchemaAspectId {
    let kind = [field.shape().kind().wire_tag()];
    let parts: [&[u8]; 4] = [owner.as_bytes(), b"field", field.name().as_bytes(), &kind];
    let digest = derive(Domain::Aspect, &parts);
    let [b0, b1, b2, b3, ..] = digest;
    SchemaAspectId::new(u32::from_le_bytes([b0, b1, b2, b3]).max(1))
}

/// A comparable field value that can condition a [`Hop`] predicate without
/// exposing raw engine `Value`s.
// v2-guard: law-trait
pub trait HopValue: FieldType {
    #[doc(hidden)]
    fn into_hop_value(self) -> Value;
}

macro_rules! direct_hop_value {
    ($($ty:ty => $make:path;)*) => {$(
        impl HopValue for $ty {
            fn into_hop_value(self) -> Value {
                $make(self)
            }
        }
    )*};
}

direct_hop_value! {
    bool => Value::Bool;
    i64 => Value::Int;
    u64 => Value::UInt;
    CanonicalF64 => Value::Float;
    Decimal => Value::decimal;
    BigInt => Value::big_int;
    CivilDate => Value::Date;
    Timestamp => Value::Timestamp;
    PersistentNameId => Value::name;
    Stamp => Value::Stamp;
}

macro_rules! narrow_hop_int {
    ($($ty:ty => $variant:ident($wide:ty);)*) => {$(
        impl HopValue for $ty {
            fn into_hop_value(self) -> Value {
                Value::$variant(<$wide>::from(self))
            }
        }
    )*};
}

narrow_hop_int! {
    i8 => Int(i64);
    i16 => Int(i64);
    i32 => Int(i64);
    u8 => UInt(u64);
    u16 => UInt(u64);
    u32 => UInt(u64);
}

impl<const N: usize> HopValue for BoundedString<N> {
    fn into_hop_value(self) -> Value {
        Value::text(self.into_string())
    }
}

impl<const N: usize> HopValue for Label<N> {
    fn into_hop_value(self) -> Value {
        Value::text(self.as_str().to_owned())
    }
}

impl<const N: usize> HopValue for InlineBytes<N> {
    fn into_hop_value(self) -> Value {
        Value::Bytes(self.into_raw_bytes())
    }
}

impl<E: WorthEntity> HopValue for EntityRef<E> {
    fn into_hop_value(self) -> Value {
        Value::Entity(self.id())
    }
}

impl HopValue for Principal {
    fn into_hop_value(self) -> Value {
        Value::Entity(self.id())
    }
}

/// One typed step of a [`PathRule`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Hop(worth_authz::Hop);

impl Hop {
    /// Out along declared relation `R`.
    pub fn out<R: WorthRelation>() -> Self {
        Self(worth_authz::Hop::out(R::RELATION.kind()))
    }

    /// Back against declared relation `R`: to the entities pointing through it.
    pub fn back<R: WorthRelation>() -> Self {
        Self(worth_authz::Hop::back(R::RELATION.kind()))
    }

    /// Keep only reached entities whose `field` satisfies `comparison` against `value`.
    #[must_use]
    pub fn when<E: WorthEntity, T: HopValue, const I: u16>(
        self,
        field: FieldRef<E, T, I>,
        comparison: Comparison,
        value: T,
    ) -> Self {
        let _ = field;
        let decl = match E::FIELDS.get(usize::from(I)) {
            Some(decl) => decl,
            None => return self,
        };
        let aspect = field_aspect_id(E::ROW_NAME, decl);
        let predicate = worth_authz::HopPredicate::new(
            worth_authz::FieldRef::new(aspect, 0),
            comparison,
            value.into_hop_value(),
        );
        Self(self.0.when(predicate))
    }

    #[must_use]
    pub fn when_eq<E: WorthEntity, T: HopValue, const I: u16>(
        self,
        field: FieldRef<E, T, I>,
        value: T,
    ) -> Self {
        self.when(field, Comparison::Eq, value)
    }

    #[must_use]
    pub fn when_ne<E: WorthEntity, T: HopValue, const I: u16>(
        self,
        field: FieldRef<E, T, I>,
        value: T,
    ) -> Self {
        self.when(field, Comparison::Ne, value)
    }

    #[must_use]
    pub fn when_lt<E: WorthEntity, T: HopValue, const I: u16>(
        self,
        field: FieldRef<E, T, I>,
        value: T,
    ) -> Self {
        self.when(field, Comparison::Lt, value)
    }

    #[must_use]
    pub fn when_le<E: WorthEntity, T: HopValue, const I: u16>(
        self,
        field: FieldRef<E, T, I>,
        value: T,
    ) -> Self {
        self.when(field, Comparison::Le, value)
    }

    #[must_use]
    pub fn when_gt<E: WorthEntity, T: HopValue, const I: u16>(
        self,
        field: FieldRef<E, T, I>,
        value: T,
    ) -> Self {
        self.when(field, Comparison::Gt, value)
    }

    #[must_use]
    pub fn when_ge<E: WorthEntity, T: HopValue, const I: u16>(
        self,
        field: FieldRef<E, T, I>,
        value: T,
    ) -> Self {
        self.when(field, Comparison::Ge, value)
    }

    #[must_use]
    pub fn when_starts_with<E: WorthEntity, T: HopValue, const I: u16>(
        self,
        field: FieldRef<E, T, I>,
        prefix: T,
    ) -> Self {
        const {
            assert!(
                matches!(T::SHAPE.kind(), worth_value::ValueKind::Text),
                "when_starts_with requires a text field"
            );
        }
        self.when(field, Comparison::StartsWith, prefix)
    }

    #[doc(hidden)]
    pub fn into_raw(self) -> worth_authz::Hop {
        self.0
    }
}

/// A bounded chain of typed [`Hop`]s from a row's entity to the audience.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PathRule(worth_authz::PathRule);

impl PathRule {
    pub fn allow(rights: Rights) -> Self {
        Self(worth_authz::PathRule::allow(rights))
    }

    pub fn deny(rights: Rights) -> Self {
        Self(worth_authz::PathRule::deny(rights))
    }

    #[must_use]
    pub fn hop(self, hop: Hop) -> Self {
        Self(self.0.hop(hop.into_raw()))
    }

    #[must_use]
    pub fn for_purpose(self, purpose: PurposeId) -> Self {
        Self(self.0.for_purpose(purpose))
    }

    #[doc(hidden)]
    pub fn into_raw(self) -> worth_authz::PathRule {
        self.0
    }
}

/// Typed relationship-based authorization policy over declared relations.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct RebacPolicy(worth_authz::RebacPolicy);

impl RebacPolicy {
    pub fn new() -> Self {
        Self(worth_authz::RebacPolicy::new())
    }

    /// Grants on an entity also cover entities that point at it through `R`.
    #[must_use]
    pub fn inherit_through<R: WorthRelation>(self) -> Self {
        Self(self.0.inherit_through(R::RELATION.kind()))
    }

    /// Withholds `abilities` on a row whose entity points through `R` at the audience.
    #[must_use]
    pub fn deny_on_relation<R: WorthRelation>(self, abilities: Rights) -> Self {
        Self(self.0.deny_on_relation(R::RELATION.kind(), abilities))
    }

    /// Decides rows by `rule` too.
    #[must_use]
    pub fn path(self, rule: PathRule) -> Self {
        Self(self.0.path(rule.into_raw()))
    }

    #[must_use]
    pub fn with_traversal_budget(self, entities: usize) -> Self {
        Self(self.0.with_traversal_budget(entities))
    }

    #[must_use]
    pub fn with_abilities(self, abilities: Rights) -> Self {
        Self(self.0.with_abilities(abilities))
    }

    #[doc(hidden)]
    pub fn from_raw(raw: worth_authz::RebacPolicy) -> Self {
        Self(raw)
    }

    #[doc(hidden)]
    pub fn into_raw(self) -> worth_authz::RebacPolicy {
        self.0
    }

    #[doc(hidden)]
    pub fn as_raw(&self) -> &worth_authz::RebacPolicy {
        &self.0
    }
}

/// How every read, write and merge of a program's branches is authorized.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BranchAuthorization(worth_authz::BranchAuthorization);

impl BranchAuthorization {
    pub fn all_from(policy: RebacPolicy) -> Self {
        Self(worth_authz::BranchAuthorization::all_from(
            policy.into_raw(),
        ))
    }

    #[doc(hidden)]
    pub fn policy(&self) -> &worth_authz::RebacPolicy {
        self.0.policy()
    }

    #[doc(hidden)]
    pub fn into_raw(self) -> worth_authz::BranchAuthorization {
        self.0
    }

    #[doc(hidden)]
    pub fn as_raw(&self) -> &worth_authz::BranchAuthorization {
        &self.0
    }
}
