//! Storage classification belongs to the declaration, never to an open codec.
//! A derived record can contain a byte scalar, but a sequence of bytes is
//! opaque. A reference needs a row-level binding and cannot enter a record.

use super::{
    BlobField, BoundedString, BoundedVec, DeltaSum, FieldType, FormulaField, InlineBytes, Label,
    NameStanding, SpatialBox, Summand,
};
use crate::refusal::NoRefusal;
use crate::Verdict;
use std::collections::{BTreeMap, BTreeSet};
use worth_value::{
    BigInt, BlobRef, CanonicalF32, CanonicalF64, CivilDate, Decimal, PersistentNameId, References,
    SecretEnvelope, SecretField, Timestamp,
};

pub enum Ordinary {}
pub enum Structural {}
#[doc(hidden)]
pub enum __DerivedByte {}
#[doc(hidden)]
pub enum __DerivedSlot {}

mod private {
    // v2-guard: law-trait
    pub trait Profile {}
    // v2-guard: law-trait
    pub trait Stored {}
    // v2-guard: law-trait
    pub trait Admitted<P> {}
    // v2-guard: law-trait
    pub trait Value {}
}

/// The storage policy inherited by every member of a disclosure class.
// v2-guard: law-trait
pub trait Profile: private::Profile {
    const STRUCTURAL: bool;
}
impl private::Profile for Ordinary {}
impl Profile for Ordinary {
    const STRUCTURAL: bool = false;
}
impl private::Profile for Structural {}
impl Profile for Structural {
    const STRUCTURAL: bool = true;
}

/// Built-in or derived storage with a known declaration identity.
// v2-guard: law-trait
pub trait StoredField: FieldType + private::Stored + 'static {}
impl<T: FieldType> private::Stored for T {}
impl<T: FieldType + 'static> StoredField for T {}

/// Storage allowed under the enclosing entity's profile.
#[diagnostic::on_unimplemented(
    message = "`{Self}` cannot be stored in a {P} class",
    note = "use #[worth(link = Relation)] EntityRef<T> or Label<N> for display text"
)]
// v2-guard: law-trait
pub trait AdmittedIn<P: Profile>: StoredField + private::Admitted<P> {}
#[diagnostic::do_not_recommend]
impl<T: StoredField, P: Profile> AdmittedIn<P> for T where T: private::Admitted<P> {}
impl<T: StoredField> private::Admitted<Ordinary> for T {}
impl<T: StoredField> private::Admitted<Structural> for T where T::Storage: StructuralSlot {}

// v2-guard: law-trait
pub trait StructuralSlot {}
impl StructuralSlot for Structural {}
impl StructuralSlot for __DerivedByte {}
impl StructuralSlot for __DerivedSlot {}

impl private::Value for Structural {}
impl private::Value for __DerivedByte {}
#[doc(hidden)]
#[diagnostic::on_unimplemented(message = "`{Self}` cannot be nested in a structural value")]
// v2-guard: law-trait
pub trait __DerivedValue: __DerivedFieldMarker {}
#[diagnostic::do_not_recommend]
impl<T: __DerivedFieldMarker> __DerivedValue for T where T::Storage: private::Value {}

#[doc(hidden)]
// v2-guard: law-trait
pub trait __DerivedKind {
    type Sequence: __DerivedKind;
    type Optional: __DerivedKind;
    /// A value holding this storage beside `Other`.
    type Beside<Other: __DerivedKind>: __DerivedKind;
    type Nested: __DerivedKind;
    const NESTED: bool;
    const STRUCTURAL: bool;
}
macro_rules! kind {
    ($k:ty, $sequence:ty, $optional:ty, $nested_kind:ty, $beside:ident => $joined:ty, $allowed:expr, $nested:expr) => {
        impl __DerivedKind for $k {
            type Sequence = $sequence;
            type Optional = $optional;
            type Nested = $nested_kind;
            type Beside<$beside: __DerivedKind> = $joined;
            const STRUCTURAL: bool = $allowed;
            const NESTED: bool = $nested;
        }
    };
}
kind!(Ordinary, Ordinary, Ordinary, Ordinary, K => Ordinary, false, false);
kind!(Structural, Structural, Structural, Structural, K => K::Nested, true, true);
kind!(__DerivedByte, Ordinary, Structural, Structural, K => K::Nested, true, true);
kind!(__DerivedSlot, Ordinary, __DerivedSlot, Ordinary, K => Ordinary, true, false);

/// Storage facts inherited from every component of a composite.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
// v2-guard: plain-data
pub struct __DerivedLayout {
    pub references: References,
    // An unknown codec makes the overall classification unknown, but
    // cannot erase a persistent name in a different component.
    pub(crate) names: bool,
    pub labels: bool,
}
impl __DerivedLayout {
    pub const fn new(references: References) -> Self {
        Self {
            references,
            names: matches!(references, References::Names | References::Both),
            labels: false,
        }
    }
    pub const fn combine(self, other: Self) -> Self {
        Self {
            references: self.references.combine(other.references),
            names: self.names || other.names,
            labels: self.labels || other.labels,
        }
    }
}

/// Reserved to the platform and the binary derive by both application guards.
#[doc(hidden)]
// v2-guard: law-trait
pub trait __DerivedFieldMarker {
    type Storage: __DerivedKind;
    /// Opt in only for bounded evidence without references or secrets.
    const REFUSAL_EVIDENCE: bool = false;
    /// True only for structs derived with `#[derive(WorthBinaryValue)]`.
    const DERIVED_STRUCT: bool = false;
    /// False for unbounded `String`, `Arc<str>`, and raw `Vec<u8>`.
    const ADMITTED_BINARY: bool = true;
    /// True only for bare `u8`, so `Vec<u8>` is semantically refused even
    /// behind a type alias.
    const IS_RAW_BYTE: bool = false;
    const CONTENT: __DerivedLayout = __DerivedLayout::new(References::None);
    fn visit_derived_structs(_visit: &mut dyn FnMut(worth_value::TypeFingerprint)) {}
}

/// At a concrete derive site Rust resolves the inherent constant when a
/// descriptor exists. Otherwise only the fallback trait constant is in
/// scope. An application codec has no way to override the fallback.
#[doc(hidden)]
pub struct __DerivedProbe<T>(std::marker::PhantomData<T>);
#[doc(hidden)]
// v2-guard: law-trait
pub trait __DerivedFallback {
    const REFUSAL_EVIDENCE: bool = false;
    const DERIVED_STRUCT: bool = false;
    const ADMITTED_BINARY: bool = true;
    const LAYOUT: __DerivedLayout = __DerivedLayout::new(References::Unknown);
    const STRUCTURAL: bool = false;
    fn visit_structs(_visit: &mut dyn FnMut(worth_value::TypeFingerprint)) {}
}
impl<T> __DerivedFallback for __DerivedProbe<T> {}
impl<T: __DerivedFieldMarker> __DerivedProbe<T> {
    pub const REFUSAL_EVIDENCE: bool = T::REFUSAL_EVIDENCE;
    pub const DERIVED_STRUCT: bool = T::DERIVED_STRUCT;
    pub const ADMITTED_BINARY: bool = T::ADMITTED_BINARY;
    pub const LAYOUT: __DerivedLayout = T::CONTENT;
    pub const STRUCTURAL: bool = T::Storage::NESTED;
    pub fn visit_structs(visit: &mut dyn FnMut(worth_value::TypeFingerprint)) {
        T::visit_derived_structs(visit);
    }
}

macro_rules! scalars {
    ($kind:ty, $evidence:literal; $($ty:ty),*) => {$(impl __DerivedFieldMarker for $ty {type Storage = $kind; const REFUSAL_EVIDENCE: bool = $evidence;})*};
}
scalars!(Structural, false; BigInt);
scalars!(Structural, true; bool, i8, i16, i32, i64, i128, u16, u32, u64, u128, Decimal, CanonicalF64, CivilDate, Timestamp, worth_id::ScopeKey);
impl __DerivedFieldMarker for u8 {
    type Storage = __DerivedByte;
    const REFUSAL_EVIDENCE: bool = true;
    const IS_RAW_BYTE: bool = true;
}
scalars!(Structural, true; NoRefusal);
scalars!(Ordinary, false; worth_value::RawBytes, worth_id::Stamp, BlobRef, SecretEnvelope);
impl __DerivedFieldMarker for String {
    type Storage = Ordinary;
    const ADMITTED_BINARY: bool = false;
}
impl __DerivedFieldMarker for std::sync::Arc<str> {
    type Storage = Ordinary;
    const ADMITTED_BINARY: bool = false;
}
// Only direct fields perform the finite binary32 conversion. The raw
// binary32 codec also represents infinities and canonical NaN.
scalars!(__DerivedSlot, false; NameStanding, CanonicalF32);
impl __DerivedFieldMarker for worth_id::EntityId {
    type Storage = Ordinary;
    const CONTENT: __DerivedLayout = __DerivedLayout::new(References::Entities);
}
impl __DerivedFieldMarker for PersistentNameId {
    type Storage = Ordinary;
    const CONTENT: __DerivedLayout = __DerivedLayout::new(References::Names);
}
impl<const N: usize> __DerivedFieldMarker for Label<N> {
    const REFUSAL_EVIDENCE: bool = true;
    type Storage = Structural;
    const CONTENT: __DerivedLayout = __DerivedLayout {
        labels: true,
        ..__DerivedLayout::new(References::None)
    };
}
impl<const N: usize> __DerivedFieldMarker for BoundedString<N> {
    const REFUSAL_EVIDENCE: bool = true;
    type Storage = Ordinary;
}
impl<const N: usize> __DerivedFieldMarker for InlineBytes<N> {
    const REFUSAL_EVIDENCE: bool = true;
    type Storage = Ordinary;
}
impl<const N: usize> __DerivedFieldMarker for SpatialBox<N> {
    const REFUSAL_EVIDENCE: bool = true;
    type Storage = Structural;
}
impl<T: Summand> __DerivedFieldMarker for DeltaSum<T> {
    type Storage = T::Storage;
    const CONTENT: __DerivedLayout = T::CONTENT;
}
impl<T> __DerivedFieldMarker for FormulaField<T> {
    type Storage = Ordinary;
}
impl<T: __DerivedFieldMarker> __DerivedFieldMarker for Option<T> {
    const REFUSAL_EVIDENCE: bool = T::REFUSAL_EVIDENCE;
    const ADMITTED_BINARY: bool = T::ADMITTED_BINARY;
    type Storage = <T::Storage as __DerivedKind>::Optional;
    const CONTENT: __DerivedLayout = T::CONTENT;
    fn visit_derived_structs(visit: &mut dyn FnMut(worth_value::TypeFingerprint)) {
        T::visit_derived_structs(visit);
    }
}
macro_rules! sequence {
    ($container:ty) => {
        impl<T: __DerivedFieldMarker, const N: usize> __DerivedFieldMarker for $container {
            const REFUSAL_EVIDENCE: bool = T::REFUSAL_EVIDENCE;
            const ADMITTED_BINARY: bool = T::ADMITTED_BINARY;
            type Storage = <T::Storage as __DerivedKind>::Sequence;
            const CONTENT: __DerivedLayout = T::CONTENT;
            fn visit_derived_structs(visit: &mut dyn FnMut(worth_value::TypeFingerprint)) {
                T::visit_derived_structs(visit);
            }
        }
    };
}
sequence!([T; N]);
sequence!(BoundedVec<T,N>);
macro_rules! ordinary {
    ($($container:ty),*) => {$(
        impl<T: __DerivedFieldMarker> __DerivedFieldMarker for $container {
            const ADMITTED_BINARY: bool = T::ADMITTED_BINARY;
            type Storage = Ordinary;
            const CONTENT: __DerivedLayout = T::CONTENT;
            fn visit_derived_structs(visit: &mut dyn FnMut(worth_value::TypeFingerprint)) {
                T::visit_derived_structs(visit);
            }
        }
    )*};
}
ordinary!(BlobField<T>, SecretField<T>, BTreeSet<T>);
impl<T: __DerivedFieldMarker> __DerivedFieldMarker for Vec<T> {
    const ADMITTED_BINARY: bool = T::ADMITTED_BINARY && !T::IS_RAW_BYTE;
    type Storage = Ordinary;
    const CONTENT: __DerivedLayout = T::CONTENT;
    fn visit_derived_structs(visit: &mut dyn FnMut(worth_value::TypeFingerprint)) {
        T::visit_derived_structs(visit);
    }
}
macro_rules! pair {
    ($container:ty) => {
        impl<A: __DerivedFieldMarker, B: __DerivedFieldMarker> __DerivedFieldMarker for $container {
            const ADMITTED_BINARY: bool = A::ADMITTED_BINARY && B::ADMITTED_BINARY;
            type Storage = Ordinary;
            const CONTENT: __DerivedLayout = A::CONTENT.combine(B::CONTENT);
            fn visit_derived_structs(visit: &mut dyn FnMut(worth_value::TypeFingerprint)) {
                A::visit_derived_structs(visit);
                B::visit_derived_structs(visit);
            }
        }
    };
}
/// Check evidence is held as its proof and its reason are.
impl<P: __DerivedFieldMarker, R: __DerivedFieldMarker> __DerivedFieldMarker for Verdict<P, R> {
    const ADMITTED_BINARY: bool = P::ADMITTED_BINARY && R::ADMITTED_BINARY;
    type Storage = <P::Storage as __DerivedKind>::Beside<R::Storage>;
    const CONTENT: __DerivedLayout = P::CONTENT.combine(R::CONTENT);
    fn visit_derived_structs(visit: &mut dyn FnMut(worth_value::TypeFingerprint)) {
        P::visit_derived_structs(visit);
        R::visit_derived_structs(visit);
    }
}
pair!(BTreeMap<A,B>);
pair!((A, B));
