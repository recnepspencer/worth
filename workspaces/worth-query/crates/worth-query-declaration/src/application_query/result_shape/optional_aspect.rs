//! One explicit parent-optional result slot; the schema child stays Required.
use super::*;
use crate::archive_decode_authority::ARCHIVE_DECODE;
impl<Schema, Query, Entity, Row, Binding>
    ApplicationQueryResultShapeBuilder<Schema, Query, Entity, Row, Binding>
where
    Binding: ApplicationStructuredValueBinding<Value = Row>,
{
    pub fn optional_aspect_field<Slot, Aspect, Field, Value>(
        mut self,
        field: crate::application_query::ApplicationQueryOptionalAspectFieldRef<
            Query,
            Slot,
            Schema,
            Field,
        >,
    ) -> Self
    where
        Field: crate::application_schema::fragment::RecordSelection<
            Entity = Entity,
            Aspect = Aspect,
            Value = Value,
        >,
        Query: ApplicationQueryMarkerIdentity<Schema>,
        Slot: WorthQueryPortableType,
    {
        push_optional_aspect_field(
            &mut self.field_expectations,
            &mut self.fields,
            Query::QUERY_TYPE_IDENTITY,
            Slot::PORTABLE_TYPE_IDENTITY,
            field.binding_recipe(),
            field.contract(),
        );
        self
    }
}

fn push_optional_aspect_field(
    expectations: &mut Vec<crate::application_schema::ApplicationFieldBindingRecipe>,
    fields: &mut Vec<ApplicationQueryResultField>,
    query_type: crate::portable_identity::WorthQueryPortableTypeIdentity,
    slot_type: crate::portable_identity::WorthQueryPortableTypeIdentity,
    recipe: crate::application_schema::ApplicationFieldBindingRecipe,
    contract: super::super::result_slot_key::ApplicationQueryResultFieldSlotContract<'static>,
) {
    expectations.push(recipe);
    fields.push(ApplicationQueryResultField::from_untrusted_parts(
        ARCHIVE_DECODE,
        WorthQueryPortableApplicationQueryResultFieldParts {
            query_type,
            slot_type,
            entity: contract.entity.to_owned(),
            aspect: contract.aspect.to_owned(),
            field: contract.field.to_owned(),
            output_name: contract.output_name.to_owned(),
            scalar_family: contract.scalar_family,
            value_type: contract.value_type,
            presence: contract.presence,
            relation_field: contract.relation_field,
        },
    ));
}
