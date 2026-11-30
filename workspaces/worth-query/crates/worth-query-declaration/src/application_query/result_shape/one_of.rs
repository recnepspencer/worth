//! A one-of slot adds one field per stored case column.
use super::*;
use crate::application_query::one_of::column_presence;
use crate::application_query::ApplicationQueryOneOfRef;
use crate::application_schema::fragment::{CaseRows, DeclaredOneOf, Fragment, OneOf};

impl<Schema, Query, Entity, Row, Binding>
    ApplicationQueryResultShapeBuilder<Schema, Query, Entity, Row, Binding>
where
    Binding: ApplicationStructuredValueBinding<Value = Row>,
{
    pub fn one_of<Slot, G, Presence>(
        mut self,
        selector: ApplicationQueryOneOfRef<Query, Slot, Schema, G, Presence>,
    ) -> Self
    where
        G: DeclaredOneOf<Entity = Entity>,
        G::Cases: CaseRows<<G::Fragment as Fragment>::Bindings, <G as OneOf>::Row>,
        Query: ApplicationQueryMarkerIdentity<Schema>,
        Slot: WorthQueryPortableType,
    {
        // Schema installation refuses a record whose columns do not resolve,
        // so such a group has no schema member for any field added here.
        for column in selector.columns(None).unwrap_or_default() {
            let key = selector.column_key(&column);
            // A presence column is never an authored selection; the record's own
            // shape declares it, and only its case is projected.
            if !column.is_presence() {
                self.field_expectations.push(column.recipe().clone());
            }
            self.fields
                .push(ApplicationQueryResultField::from_untrusted_parts(
                    ARCHIVE_DECODE,
                    WorthQueryPortableApplicationQueryResultFieldParts {
                        query_type: key.query_identity(),
                        slot_type: key.slot_identity(),
                        entity: selector.entity().to_owned(),
                        aspect: column.aspect().to_owned(),
                        field: column.field().to_owned(),
                        output_name: selector.column_output(&column),
                        scalar_family: column.recipe().scalar_family(),
                        value_type: column.recipe().binding_identity().clone(),
                        presence: column_presence(&column),
                        relation_field: false,
                    },
                ));
        }
        self
    }
}
