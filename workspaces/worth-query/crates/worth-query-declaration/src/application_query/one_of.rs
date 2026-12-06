//! A one-of query slot selects every stored column of its group, or of a
//! compile-time verified case subset.
//!
//! Handwritten case-subset selectors use [`worth_query_one_of_cases!`] to build
//! a [`OneOfCaseSelection`], proving group membership, non-emptiness, and
//! post-type-resolution uniqueness at compile time:
//!
//! ```
//! use worth_query_declaration::facade::application_query::{ApplicationQueryOneOfRef, OneOfCaseSelection};
//! use worth_query_declaration::facade::application_schema::{fragment::*, *};
//! use worth_query_declaration::worth_query_one_of_cases;
//! # struct Set; impl BindingSet for Set { type Work<'a> = ValueDecodeAdmission<'a>; fn with_admission<T>(w: &mut Self::Work<'_>, r: impl FnOnce(&mut ValueDecodeAdmission<'_>) -> T) -> T { r(w) } }
//! # impl Scalar<u64> for Set { type Binding = U64ApplicationValueBinding; }
//! # struct Dim; impl Entity for Dim { type Placement = worth_query_declaration::facade::application_schema::fragment::Inherited; const NAME: &'static str = "Dim"; type Aspects = (Exclusive<Kinds>,); type Relations = (); }
//! # struct Length; impl Aspect for Length { const NAME: &'static str = "Length"; type Row = u64; }
//! # struct Angle; impl Aspect for Angle { const NAME: &'static str = "Angle"; type Row = u64; }
//! # struct Kinds; impl OneOf for Kinds { type Row = u64; type Cases = (Length, Angle); }
//! # impl DeclaredOneOf for Kinds { const NAME: &'static str = "Kinds"; type Fragment = Frag; type Entity = Dim; }
//! # struct Frag; impl Fragment for Frag { type Truth = worth_query_declaration::facade::application_schema::fragment::Branched; const NAME: &'static str = "frag"; type Bindings = Set; type Members = (Dim,); }
//! let selected: OneOfCaseSelection<Kinds> = worth_query_one_of_cases!(Kinds => Length, Angle);
//! let _slot = ApplicationQueryOneOfRef::<(), (), (), Kinds, _>::optional_cases("kind", selected);
//! ```
//!
//! Raw case strings (`&["Lenght"]` or `&[]`), empty selections, foreign cases,
//! type-alias duplicates, and cross-group variance coercions all refuse to
//! compile:
//!
//! ```compile_fail,E0308
//! # use worth_query_declaration::facade::application_query::ApplicationQueryOneOfRef;
//! # use worth_query_declaration::facade::application_schema::{fragment::*, *};
//! # struct Set; impl BindingSet for Set { type Work<'a> = ValueDecodeAdmission<'a>; fn with_admission<T>(w: &mut Self::Work<'_>, r: impl FnOnce(&mut ValueDecodeAdmission<'_>) -> T) -> T { r(w) } }
//! # impl Scalar<u64> for Set { type Binding = U64ApplicationValueBinding; }
//! # struct Dim; impl Entity for Dim { type Placement = worth_query_declaration::facade::application_schema::fragment::Inherited; const NAME: &'static str = "Dim"; type Aspects = (Exclusive<Kinds>,); type Relations = (); }
//! # struct Length; impl Aspect for Length { const NAME: &'static str = "Length"; type Row = u64; }
//! # struct Kinds; impl OneOf for Kinds { type Row = u64; type Cases = (Length,); }
//! # impl DeclaredOneOf for Kinds { const NAME: &'static str = "Kinds"; type Fragment = Frag; type Entity = Dim; }
//! # struct Frag; impl Fragment for Frag { type Truth = worth_query_declaration::facade::application_schema::fragment::Branched; const NAME: &'static str = "frag"; type Bindings = Set; type Members = (Dim,); }
//! let _ = ApplicationQueryOneOfRef::<(), (), (), Kinds, _>::optional_cases("kind", &["Lenght"]);
//! ```
//!
//! ```compile_fail
//! # use worth_query_declaration::worth_query_one_of_cases;
//! # struct Kinds;
//! let _ = worth_query_one_of_cases!(Kinds => );
//! ```
//!
//! ```compile_fail,E0277
//! # use worth_query_declaration::facade::application_schema::{fragment::*, *};
//! # use worth_query_declaration::worth_query_one_of_cases;
//! # struct Set; impl BindingSet for Set { type Work<'a> = ValueDecodeAdmission<'a>; fn with_admission<T>(w: &mut Self::Work<'_>, r: impl FnOnce(&mut ValueDecodeAdmission<'_>) -> T) -> T { r(w) } }
//! # impl Scalar<u64> for Set { type Binding = U64ApplicationValueBinding; }
//! # struct Dim; impl Entity for Dim { type Placement = worth_query_declaration::facade::application_schema::fragment::Inherited; const NAME: &'static str = "Dim"; type Aspects = (Exclusive<Kinds>,); type Relations = (); }
//! # struct Length; impl Aspect for Length { const NAME: &'static str = "Length"; type Row = u64; }
//! # struct Foreign; impl Aspect for Foreign { const NAME: &'static str = "Foreign"; type Row = u64; }
//! # struct Kinds; impl OneOf for Kinds { type Row = u64; type Cases = (Length,); }
//! # impl DeclaredOneOf for Kinds { const NAME: &'static str = "Kinds"; type Fragment = Frag; type Entity = Dim; }
//! # struct Frag; impl Fragment for Frag { type Truth = worth_query_declaration::facade::application_schema::fragment::Branched; const NAME: &'static str = "frag"; type Bindings = Set; type Members = (Dim,); }
//! let _ = worth_query_one_of_cases!(Kinds => Foreign);
//! ```
//!
//! ```compile_fail,E0080
//! # use worth_query_declaration::facade::application_schema::{fragment::*, *};
//! # use worth_query_declaration::worth_query_one_of_cases;
//! # struct Set; impl BindingSet for Set { type Work<'a> = ValueDecodeAdmission<'a>; fn with_admission<T>(w: &mut Self::Work<'_>, r: impl FnOnce(&mut ValueDecodeAdmission<'_>) -> T) -> T { r(w) } }
//! # impl Scalar<u64> for Set { type Binding = U64ApplicationValueBinding; }
//! # struct Dim; impl Entity for Dim { type Placement = worth_query_declaration::facade::application_schema::fragment::Inherited; const NAME: &'static str = "Dim"; type Aspects = (Exclusive<Kinds>,); type Relations = (); }
//! # struct Length; impl Aspect for Length { const NAME: &'static str = "Length"; type Row = u64; }
//! # struct Kinds; impl OneOf for Kinds { type Row = u64; type Cases = (Length,); }
//! # impl DeclaredOneOf for Kinds { const NAME: &'static str = "Kinds"; type Fragment = Frag; type Entity = Dim; }
//! # struct Frag; impl Fragment for Frag { type Truth = worth_query_declaration::facade::application_schema::fragment::Branched; const NAME: &'static str = "frag"; type Bindings = Set; type Members = (Dim,); }
//! type LengthAlias = Length;
//! let _ = worth_query_one_of_cases!(Kinds => LengthAlias, Length);
//! ```
//!
//! ```compile_fail,E0308
//! # use std::marker::PhantomData;
//! # use worth_query_declaration::facade::application_query::OneOfCaseSelection;
//! struct Group<T>(PhantomData<T>);
//! fn coerce(s: OneOfCaseSelection<Group<fn(&())>>) -> OneOfCaseSelection<Group<fn(&'static ())>> {
//!     s
//! }
//! ```
use super::result_slot_key::ApplicationQueryResultFieldSlotContract;
use super::{
    ApplicationQueryMarkerIdentity, ApplicationQueryResultFieldPresence,
    ApplicationQueryResultSlotKey,
};
use crate::application_schema::fragment::{
    Aspect, CaseColumn, CaseRows, DeclaredOneOf, Entity, Fragment, GroupWitness, In, OneOf,
    OptionalGroupWitness, RecordRefusal,
};
use crate::application_schema::ApplicationFieldPresence;
use crate::archive_decode_authority::ARCHIVE_DECODE;
use crate::portable_identity::{WorthQueryPortableType, WorthQueryPortableTypeIdentity};
use std::marker::PhantomData;

/// The group always has exactly one case; the slot projects its enum.
pub struct RequiredOneOf(());
/// The group may have no case; the slot projects `Option` of its enum.
pub struct OptionalOneOf(());

mod sealed {
    pub trait OneOfGroupKind {}
    impl OneOfGroupKind for super::GroupWitness {}
    impl OneOfGroupKind for super::OptionalGroupWitness {}
}

/// Either `Exclusive<G>` or `Option<Exclusive<G>>` on the declaring entity.
#[doc(hidden)]
pub trait OneOfGroupKind: sealed::OneOfGroupKind {}
impl<T: sealed::OneOfGroupKind> OneOfGroupKind for T {}

/// A compile-time verified case aspect name belonging to `G::Cases`.
pub struct OneOfCaseName<G> {
    name: &'static str,
    marker: PhantomData<fn(G) -> G>,
}

impl<G> Copy for OneOfCaseName<G> {}
impl<G> Clone for OneOfCaseName<G> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<G> OneOfCaseName<G> {
    /// The wire case name of this verified case aspect.
    pub const fn as_str(self) -> &'static str {
        self.name
    }
}

/// Proves at compile time that case aspect `A` belongs to `G::Cases` and
/// returns its group-verified case name for case-subset projection.
#[doc(hidden)]
pub const fn one_of_case_name<G, A, P>() -> OneOfCaseName<G>
where
    G: DeclaredOneOf,
    A: Aspect + In<G::Cases, P, G::Entity>,
{
    OneOfCaseName {
        name: A::NAME,
        marker: PhantomData,
    }
}

/// A non-empty, pairwise-distinct, group-verified subset of `G`'s cases.
///
/// Construct via [`worth_query_one_of_cases!`](crate::worth_query_one_of_cases)
/// or `#[worth_query(one_of = Group, cases(CaseA, CaseB))]`. Both enforce group
/// membership, non-emptiness, and post-type-resolution uniqueness at compile
/// time.
pub struct OneOfCaseSelection<G: 'static> {
    cases: &'static [OneOfCaseName<G>],
    marker: PhantomData<fn(G) -> G>,
}

impl<G: 'static> Copy for OneOfCaseSelection<G> {}
impl<G: 'static> Clone for OneOfCaseSelection<G> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<G: DeclaredOneOf> OneOfCaseSelection<G> {
    /// Validates a static slice of group-verified case names. Intended for
    /// `const` evaluation via [`worth_query_one_of_cases!`](crate::worth_query_one_of_cases)
    /// and `#[derive(WorthQueryProjection)]`.
    #[doc(hidden)]
    pub const fn from_verified_cases(cases: &'static [OneOfCaseName<G>]) -> Self {
        assert!(
            !cases.is_empty(),
            "one-of `cases(..)` requires at least one case aspect"
        );
        let mut i = 0;
        while i < cases.len() {
            let mut j = i + 1;
            while j < cases.len() {
                assert!(
                    !str_eq(cases[i].name, cases[j].name),
                    "duplicate case aspect in one-of `cases(..)`"
                );
                j += 1;
            }
            i += 1;
        }
        Self {
            cases,
            marker: PhantomData,
        }
    }

    /// The verified case names selected for this slot.
    pub const fn cases(&self) -> &'static [OneOfCaseName<G>] {
        self.cases
    }

    fn contains(&self, case: &str) -> bool {
        self.cases.iter().any(|selected| selected.name == case)
    }
}

const fn str_eq(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    if a.len() != b.len() {
        return false;
    }
    let mut i = 0;
    while i < a.len() {
        if a[i] != b[i] {
            return false;
        }
        i += 1;
    }
    true
}

/// Builds a compile-time verified [`OneOfCaseSelection`](crate::facade::application_query::OneOfCaseSelection)
/// for handwritten [`ApplicationQueryOneOfRef::optional_cases`](crate::facade::application_query::ApplicationQueryOneOfRef::optional_cases)
/// callers.
///
/// Enforces group membership, non-emptiness, and post-type-resolution
/// uniqueness in a `const` block at compile time.
#[macro_export]
macro_rules! worth_query_one_of_cases {
    ($group:ty => $($case:ty),+ $(,)?) => {{
        const __WORTH_ONE_OF_CASE_NAMES: &[$crate::facade::application_query::OneOfCaseName<$group>] = &[
            $($crate::facade::application_query::one_of_case_name::<$group, $case, _>(),)+
        ];
        const __WORTH_ONE_OF_SELECTION: $crate::facade::application_query::OneOfCaseSelection<$group> =
            $crate::facade::application_query::OneOfCaseSelection::<$group>::from_verified_cases(
                __WORTH_ONE_OF_CASE_NAMES,
            );
        __WORTH_ONE_OF_SELECTION
    }};
}

/// A query-bound one-of slot. Each stored column is an ordinary result field
/// that schema installation checks; this reference never names one to a caller.
pub struct ApplicationQueryOneOfRef<Query, Slot, Schema, G: 'static, Presence> {
    output_name: &'static str,
    selected_cases: Option<OneOfCaseSelection<G>>,
    marker: PhantomData<fn() -> (Query, Slot, Schema, G, Presence)>,
}

impl<Query, Slot, Schema, G: 'static, Presence> Copy
    for ApplicationQueryOneOfRef<Query, Slot, Schema, G, Presence>
{
}
impl<Query, Slot, Schema, G: 'static, Presence> Clone
    for ApplicationQueryOneOfRef<Query, Slot, Schema, G, Presence>
{
    fn clone(&self) -> Self {
        *self
    }
}

impl<Query, Slot, Schema, G> ApplicationQueryOneOfRef<Query, Slot, Schema, G, RequiredOneOf>
where
    G: DeclaredOneOf,
{
    /// Selects every case of a group its entity declares as `Exclusive<G>`.
    /// Reading this slot refuses absence or any multi-case corruption across
    /// the whole group.
    pub fn required<EntityPosition>(output_name: &'static str) -> Self
    where
        G: In<
            <G::Fragment as Fragment>::Members,
            (EntityPosition, GroupWitness),
            (G::Fragment, G::Entity),
        >,
    {
        Self {
            output_name,
            selected_cases: None,
            marker: PhantomData,
        }
    }
}

impl<Query, Slot, Schema, G> ApplicationQueryOneOfRef<Query, Slot, Schema, G, OptionalOneOf>
where
    G: DeclaredOneOf,
{
    /// Selects every case of a group its entity declares as
    /// `Option<Exclusive<G>>`. Reading this slot refuses any multi-case
    /// corruption across the whole group.
    pub fn optional<EntityPosition>(output_name: &'static str) -> Self
    where
        G: In<
            <G::Fragment as Fragment>::Members,
            (EntityPosition, OptionalGroupWitness),
            (G::Fragment, G::Entity),
        >,
    {
        Self {
            output_name,
            selected_cases: None,
            marker: PhantomData,
        }
    }

    /// Selects a compile-time verified subset of `G`'s cases, whether `G` is
    /// required or optional on its entity.
    ///
    /// Unselected cases are intentionally excluded from the query's declared
    /// read footprint and project as `None`. Multiple active cases among the
    /// selected subset still refuse as corrupt on read; exclusivity against
    /// unselected cases is enforced on commit and merge by Native's
    /// `EntityAspectExclusion` rule rather than observed by this subset read.
    pub fn optional_cases<EntityPosition, GroupKind>(
        output_name: &'static str,
        selected_cases: OneOfCaseSelection<G>,
    ) -> Self
    where
        GroupKind: OneOfGroupKind,
        G: In<
            <G::Fragment as Fragment>::Members,
            (EntityPosition, GroupKind),
            (G::Fragment, G::Entity),
        >,
    {
        Self {
            output_name,
            selected_cases: Some(selected_cases),
            marker: PhantomData,
        }
    }
}

impl<Query, Slot, Schema, G, Presence> ApplicationQueryOneOfRef<Query, Slot, Schema, G, Presence>
where
    G: DeclaredOneOf,
    G::Cases: CaseRows<<G::Fragment as Fragment>::Bindings, <G as OneOf>::Row>,
    Query: ApplicationQueryMarkerIdentity<Schema>,
    Slot: WorthQueryPortableType,
{
    pub const fn output_name(&self) -> &'static str {
        self.output_name
    }

    pub fn entity(&self) -> &'static str {
        G::Entity::NAME
    }

    /// The slot type of every stored column starts with this text.
    pub fn slot_prefix(&self) -> String {
        format!("{}::", Slot::PORTABLE_TYPE_NAME)
    }

    /// The stored columns this slot selects, or those of one stored aspect.
    /// When constructed via [`Self::optional_cases`], unselected cases are
    /// intentionally omitted from the declared read footprint.
    #[doc(hidden)]
    pub fn columns(&self, aspect: Option<&str>) -> Result<Vec<CaseColumn>, RecordRefusal> {
        let mut columns = Vec::new();
        G::Cases::columns(self.entity(), aspect, &mut columns)?;
        if let Some(selected) = self.selected_cases {
            columns.retain(|column| selected.contains(column.case()));
        }
        Ok(columns)
    }

    /// The result slot that carries one stored column.
    #[doc(hidden)]
    pub fn column_key(&self, column: &CaseColumn) -> ApplicationQueryResultSlotKey {
        ApplicationQueryResultSlotKey::field(
            Query::QUERY_TYPE_IDENTITY,
            WorthQueryPortableTypeIdentity::from_untrusted(
                ARCHIVE_DECODE,
                format!("{}{}.{}", self.slot_prefix(), column.case(), column.field()),
            ),
            ApplicationQueryResultFieldSlotContract {
                entity: self.entity(),
                aspect: column.aspect(),
                field: column.field(),
                output_name: &self.column_output(column),
                scalar_family: column.recipe().scalar_family(),
                value_type: column.recipe().binding_identity().clone(),
                presence: column_presence(column),
                relation_field: false,
            },
        )
    }

    pub(super) fn column_output(&self, column: &CaseColumn) -> String {
        // An output name is one segment, so a nested column's dots are not kept.
        let field = column.field().replace('.', "/");
        format!("{}/{}/{field}", self.output_name, column.case())
    }
}

/// Every case is an optional aspect, whatever its columns require.
pub(super) fn column_presence(column: &CaseColumn) -> ApplicationQueryResultFieldPresence {
    match column.presence() {
        ApplicationFieldPresence::Optional => ApplicationQueryResultFieldPresence::Optional,
        _ => ApplicationQueryResultFieldPresence::OptionalAspect,
    }
}
