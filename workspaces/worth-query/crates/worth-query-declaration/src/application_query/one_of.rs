//! A one-of query slot selects every stored column of every case of its group.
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

/// Proves at compile time that case aspect `A` belongs to `G::Cases` and
/// returns its wire case name for case-subset projection.
#[doc(hidden)]
pub const fn one_of_case_name<G, A, P>() -> &'static str
where
    G: DeclaredOneOf,
    A: Aspect + In<G::Cases, P, G::Entity>,
{
    A::NAME
}

/// A query-bound one-of slot. Each stored column is an ordinary result field
/// that schema installation checks; this reference never names one to a caller.
pub struct ApplicationQueryOneOfRef<Query, Slot, Schema, G, Presence> {
    output_name: &'static str,
    selected_cases: Option<&'static [&'static str]>,
    marker: PhantomData<fn() -> (Query, Slot, Schema, G, Presence)>,
}

impl<Query, Slot, Schema, G, Presence> Copy
    for ApplicationQueryOneOfRef<Query, Slot, Schema, G, Presence>
{
}
impl<Query, Slot, Schema, G, Presence> Clone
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
    /// Selects a group its entity declares as `Exclusive<G>`.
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
    /// Selects a group its entity declares as `Option<Exclusive<G>>`.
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

    /// Selects a subset of `G`'s cases, whether `G` is required or optional on
    /// its entity. Unselected cases project as `None`; multiple active selected
    /// cases still refuse as corrupt.
    pub fn optional_cases<EntityPosition, GroupKind>(
        output_name: &'static str,
        selected_cases: &'static [&'static str],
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
    #[doc(hidden)]
    pub fn columns(&self, aspect: Option<&str>) -> Result<Vec<CaseColumn>, RecordRefusal> {
        let mut columns = Vec::new();
        G::Cases::columns(self.entity(), aspect, &mut columns)?;
        if let Some(selected) = self.selected_cases {
            columns.retain(|column| selected.contains(&column.case()));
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
