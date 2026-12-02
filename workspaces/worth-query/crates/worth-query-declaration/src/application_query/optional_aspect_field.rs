//! Query result selectors borrow record-derived names; schema build checks the requested column.
use super::result_slot_key::ApplicationQueryResultFieldSlotContract;
use super::{
    ApplicationQueryMarkerIdentity, ApplicationQueryResultFieldPresence,
    ApplicationQueryResultSlotKey,
};
use crate::application_schema::{
    fragment::RecordSelection, ApplicationFieldBindingRecipe, ApplicationScalarValueBinding,
};
use crate::portable_identity::{WorthQueryPortableType, WorthQueryPortableTypeIdentity};
use std::marker::PhantomData;
use worth_foundational::facade::ScalarAspectType;

/// An authored OptionalAspect projection; installation retains its checked slot contract.
pub struct ApplicationQueryOptionalAspectFieldRef<Query, Slot, Schema, Field: RecordSelection> {
    output_name: &'static str,
    source: Field,
    marker: PhantomData<fn() -> (Query, Slot, Schema)>,
}
impl<Query, Slot, Schema, Field: RecordSelection> Copy
    for ApplicationQueryOptionalAspectFieldRef<Query, Slot, Schema, Field>
{
}
impl<Query, Slot, Schema, Field: RecordSelection> Clone
    for ApplicationQueryOptionalAspectFieldRef<Query, Slot, Schema, Field>
{
    fn clone(&self) -> Self {
        *self
    }
}
impl<Query, Slot, Schema, Field: RecordSelection>
    ApplicationQueryOptionalAspectFieldRef<Query, Slot, Schema, Field>
{
    pub fn new(output_name: &'static str, field: Field) -> Self {
        Self {
            output_name,
            source: field,
            marker: PhantomData,
        }
    }
    pub const fn output_name(&self) -> &'static str {
        self.output_name
    }
    pub fn entity(&self) -> &'static str {
        self.source.entity()
    }
    pub fn aspect(&self) -> &'static str {
        self.source.aspect()
    }
    pub fn field(&self) -> &'static str {
        self.source.field()
    }
    pub const fn scalar_family(&self) -> ScalarAspectType {
        Field::Binding::SCALAR_FAMILY
    }
    pub const fn presence(&self) -> ApplicationQueryResultFieldPresence {
        ApplicationQueryResultFieldPresence::OptionalAspect
    }
    pub fn value_type(&self) -> &'static str {
        Field::Binding::IDENTITY_NAME
    }
    pub(crate) fn binding_recipe(&self) -> ApplicationFieldBindingRecipe {
        self.source.expected_recipe()
    }
    pub fn query_type(&self) -> &'static str
    where
        Query: ApplicationQueryMarkerIdentity<Schema>,
    {
        Query::QUERY_TYPE_NAME
    }
    pub fn slot_type(&self) -> &'static str
    where
        Slot: WorthQueryPortableType,
    {
        Slot::PORTABLE_TYPE_NAME
    }
    pub fn matches_slot_key(&self, key: &ApplicationQueryResultSlotKey) -> bool
    where
        Query: ApplicationQueryMarkerIdentity<Schema>,
        Slot: WorthQueryPortableType,
    {
        key.matches_field(
            Query::QUERY_TYPE_IDENTITY,
            Slot::PORTABLE_TYPE_IDENTITY,
            self.contract(),
        )
    }
    pub fn slot_key(&self) -> ApplicationQueryResultSlotKey
    where
        Query: ApplicationQueryMarkerIdentity<Schema>,
        Slot: WorthQueryPortableType,
    {
        ApplicationQueryResultSlotKey::field(
            Query::QUERY_TYPE_IDENTITY,
            Slot::PORTABLE_TYPE_IDENTITY,
            self.contract(),
        )
    }
    pub(super) fn contract(&self) -> ApplicationQueryResultFieldSlotContract<'static> {
        optional_aspect_contract(
            self.entity(),
            self.aspect(),
            self.field(),
            self.output_name,
            Field::Binding::SCALAR_FAMILY,
            Field::Binding::IDENTITY,
        )
    }
}

fn optional_aspect_contract(
    entity: &'static str,
    aspect: &'static str,
    field: &'static str,
    output_name: &'static str,
    scalar_family: ScalarAspectType,
    value_type: WorthQueryPortableTypeIdentity,
) -> ApplicationQueryResultFieldSlotContract<'static> {
    ApplicationQueryResultFieldSlotContract {
        entity,
        aspect,
        field,
        output_name,
        scalar_family,
        value_type,
        presence: ApplicationQueryResultFieldPresence::OptionalAspect,
        relation_field: false,
    }
}
