//! Payload fields on a nested row come from its incoming relation occurrence.
use super::*;
use crate::application_schema::fragment::RelationSelection;

impl<S, Q, Entity, Row, B> ApplicationQueryResultShapeBuilder<S, Q, Entity, Row, B>
where
    B: ApplicationStructuredValueBinding<Value = Row>,
    Q: ApplicationQueryMarkerIdentity<S>,
{
    /// Project a required field of the edge that supplied this nested row.
    pub fn relation_field<Slot: WorthQueryPortableType, Field: RelationSelection>(
        mut self,
        field: ApplicationQueryResultFieldRef<Q, Slot, S, Field>,
    ) -> Self {
        self.field_expectations.push(field.binding_recipe());
        self.fields.push(ApplicationQueryResultField::from_untrusted_parts(
            ARCHIVE_DECODE,
            WorthQueryPortableApplicationQueryResultFieldParts {
                query_type: Q::QUERY_TYPE_IDENTITY,
                slot_type: Slot::PORTABLE_TYPE_IDENTITY,
                entity: field.entity().to_owned(),
                aspect: field.aspect().to_owned(),
                field: field.field().to_owned(),
                output_name: field.output_name().to_owned(),
                scalar_family: Field::Binding::SCALAR_FAMILY,
                value_type: Field::Binding::IDENTITY,
                presence: ApplicationQueryResultFieldPresence::Required,
                relation_field: true,
            },
        ));
        self
    }
}
