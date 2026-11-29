use super::{
    denial, map_structural_error, WorthQueryApplicationInvariantReadView,
    WorthQueryApplicationInvariantRelation, WorthQueryInvariantAccessDenial as Denial,
    WorthQueryInvariantAccessDenialKind as Kind,
};
use worth_query_declaration::facade::application_schema::{
    fragment::RelationSelection, ApplicationReadableScalarValueBinding,
};

impl<S> WorthQueryApplicationInvariantReadView<'_, S> {
    /// Read an installed payload column through this view's relation authority.
    pub fn relation_field<R, From, To, Field>(
        &self,
        relation: &WorthQueryApplicationInvariantRelation<S, R, From, To>,
        field: Field,
    ) -> Result<Option<Field::Value>, Denial>
    where
        Field: RelationSelection<Entity = R, From = From, To = To>,
    {
        self.check_entity(relation.from(), relation.from().kind)?;
        self.check_entity(relation.to(), relation.to().kind)?;
        self.admission
            .relation(relation.relation_id(), self.relations.read_budget())?;
        let result = self.read_relation_field(relation, field);
        if let Err(cause) = &result {
            self.reads.refuse_access(cause);
        }
        result
    }

    fn read_relation_field<R, From, To, Field>(
        &self,
        relation: &WorthQueryApplicationInvariantRelation<S, R, From, To>,
        field: Field,
    ) -> Result<Option<Field::Value>, Denial>
    where
        Field: RelationSelection<Entity = R, From = From, To = To>,
    {
        let column = field.identity();
        let metadata = column
            .installed(self.content_fields.bindings.fragments())
            .map_err(|_| denial(Kind::ForeignBinding, column.field()))?;
        let field = self
            .content_fields
            .fields
            .get(metadata.recipe().locus())
            .ok_or_else(|| denial(Kind::ForeignBinding, column.field()))?;
        let id = relation.relation_id();
        let record = self
            .relations
            .relation(id)
            .map_err(|cause| map_structural_error(cause, column.entity()))?;
        self.reads.edge();
        if record.kind_id != field.kind
            || record.source != relation.from().entity_id
            || record.target != relation.to().entity_id
        {
            return Err(denial(Kind::ForeignBinding, column.entity()));
        }
        let state = self
            .aspects
            .relation_aspect_state(id)
            .map_err(|cause| map_structural_error(cause, column.field()))?;
        self.reads.field();
        let material = super::field_reads::field_material(
            state
                .get(field.locator.aspect().aspect_key())
                .map(|aspect| aspect.view()),
            field.aspect_absence,
            metadata.presence(),
            field.locator.field_path().fields().first(),
        )?;
        self.decode_scalar(
            material,
            column.field(),
            <Field::Binding as ApplicationReadableScalarValueBinding>::decode_admitted,
        )
    }
}
