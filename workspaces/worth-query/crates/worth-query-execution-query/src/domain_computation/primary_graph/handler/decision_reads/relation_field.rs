use super::*;
use worth_query_declaration::facade::application_schema::fragment::RelationSelection;

impl<S: ApplicationSchema, Binding: ApplicationMutationBinding<S>>
    DecisionReader<'_, '_, '_, S, Binding>
{
    /// Read a relation-owned field and retain the exact edge's revision.
    pub fn relation_field<Relation, From, To, Field>(
        &mut self,
        edge: &WorthQueryInvariantRelation<S, Relation, From, To>,
        field: Field,
    ) -> Result<Option<Field::Value>, HandlerExecutionDenial>
    where
        Relation: OperationReads<Binding::Operation>,
        Field: RelationSelection<Entity = Relation, From = From, To = To>,
        Field::Binding: ApplicationReadableScalarValueBinding,
    {
        let _execution = super::decision_execution(self.execution())?;
        self.reader
            .decision_relation_field(edge, field)
            .map_err(HandlerExecutionDenial::new)
    }
}
