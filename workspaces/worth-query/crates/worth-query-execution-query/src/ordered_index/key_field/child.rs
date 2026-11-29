//! Key selection through typed exactly-one or optional-one Source relations.
use super::{map_projection_denial, sealed, Stop, WorthQueryOrderedKeyField, WorthQueryOrderedTextKeyField};
use crate::facade::primary_graph::{WorthQueryManagedIndexControl, WorthQueryManagedIndexSourceRow};
use worth_query_declaration::facade::{
    application_query::{
        ApplicationManagedIndexBinding, ApplicationQueryBinding, ApplicationQueryMarkerIdentity,
        ApplicationQueryResultRelationRef, ApplicationQueryResultTraversal, ExactlyOneResult,
        OptionalOneResult,
    },
    application_schema::ApplicationSchema,
    portable_identity::WorthQueryPortableType,
};

/// A key reached through one declared to-one relation. Nest keys to select deeper paths.
#[derive(Clone, Copy, Debug)]
pub struct WorthQueryOrderedChildKey<Relation, Key> {
    relation: Relation,
    key: Key,
}

impl<Relation, Key> WorthQueryOrderedChildKey<Relation, Key> {
    pub const fn new(relation: Relation, key: Key) -> Self {
        Self { relation, key }
    }
}

impl<Relation, Key> sealed::Sealed for WorthQueryOrderedChildKey<Relation, Key> {}

impl<S, I, Relation, Key> WorthQueryOrderedKeyField<S, I>
    for WorthQueryOrderedChildKey<Relation, Key>
where
    S: ApplicationSchema,
    I: ApplicationManagedIndexBinding<S>,
    Relation: Child<S, I>,
    Key: WorthQueryOrderedKeyField<S, I>,
{
    type Value = Key::Value;

    fn read_key<D>(
        &self,
        row: &WorthQueryManagedIndexSourceRow<'_, S, I>,
        control: &WorthQueryManagedIndexControl<'_>,
    ) -> Result<Option<Self::Value>, Stop<D>> {
        let Some(child) = self.relation.child(row, control)? else {
            return Ok(None);
        };
        self.key.read_key(&child, control)
    }
}

impl<S, I, Relation, Key> WorthQueryOrderedTextKeyField<S, I>
    for WorthQueryOrderedChildKey<Relation, Key>
where
    S: ApplicationSchema,
    I: ApplicationManagedIndexBinding<S>,
    Relation: Child<S, I>,
    Key: WorthQueryOrderedTextKeyField<S, I>,
{
    fn with_key_text<Output, D>(
        &self,
        row: &WorthQueryManagedIndexSourceRow<'_, S, I>,
        control: &WorthQueryManagedIndexControl<'_>,
        body: impl FnOnce(&str) -> Result<Output, Stop<D>>,
    ) -> Result<Option<Output>, Stop<D>> {
        let Some(child) = self.relation.child(row, control)? else {
            return Ok(None);
        };
        self.key.with_key_text(&child, control, body)
    }

    fn key_present<D>(
        &self,
        row: &WorthQueryManagedIndexSourceRow<'_, S, I>,
        control: &WorthQueryManagedIndexControl<'_>,
    ) -> Result<bool, Stop<D>> {
        let Some(child) = self.relation.child(row, control)? else {
            return Ok(false);
        };
        self.key.key_present(&child, control)
    }
}

trait Child<S: ApplicationSchema, I: ApplicationManagedIndexBinding<S>>:
    Copy + Send + Sync + 'static
{
    fn child<'a, D>(
        &self,
        row: &'a WorthQueryManagedIndexSourceRow<'_, S, I>,
        control: &WorthQueryManagedIndexControl<'_>,
    ) -> Result<Option<WorthQueryManagedIndexSourceRow<'a, S, I>>, Stop<D>>;
}

macro_rules! child_projection {
    ($cardinality:ty, $read:ident, $into_optional:expr) => {
        impl<S, I, Q, Slot, Relation, From, To, Direction> Child<S, I>
            for ApplicationQueryResultRelationRef<Q, Slot, S, Relation, From, To, Direction, $cardinality>
        where
            S: ApplicationSchema + 'static,
            I: ApplicationManagedIndexBinding<S>,
            I::SourceBinding: ApplicationQueryBinding<S, Query = Q>,
            Q: ApplicationQueryMarkerIdentity<S> + 'static,
            Slot: WorthQueryPortableType + 'static,
            Relation: 'static,
            From: 'static,
            To: 'static,
            Direction: ApplicationQueryResultTraversal + 'static,
        {
            fn child<'a, D>(
                &self,
                row: &'a WorthQueryManagedIndexSourceRow<'_, S, I>,
                control: &WorthQueryManagedIndexControl<'_>,
            ) -> Result<Option<WorthQueryManagedIndexSourceRow<'a, S, I>>, Stop<D>> {
                control.checkpoint(1)?;
                let projection = row.$read(*self).map_err(|cause| map_projection_denial(cause, control))?;
                Ok(($into_optional)(projection).map(|child| row.child_row(child)))
            }
        }
    };
}

child_projection!(ExactlyOneResult, one, Some);
child_projection!(OptionalOneResult, optional, std::convert::identity);
