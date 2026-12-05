//! Bind the typed writer to the current decision's exact edge field.
use super::*;
use worth_execution::ExecutionRequest;
use worth_query_declaration::facade::application_schema::{
    fragment::RelationSelection, ApplicationEncodedScalarValue, OperationReads, OperationWrites,
};
use worth_query_execution_lineage::facade::primary_graph::application_attempt::WorthQueryApplicationObservedRelation;
use worth_query_execution_lineage::facade::primary_graph::operation_body::entity_identity::NativeIdentity;
use worth_query_installation::facade::WorthQueryInstalledApplicationValueBindingCatalog;

impl<Schema, Operation, Input, Scope>
    WorthQueryApplicationEffectProgramBuilder<Schema, Operation, Input, Scope>
{
    pub(crate) fn write_relation_field<Relation, From, To, Field>(
        &mut self,
        execution: ExecutionRequest<'_, '_>,
        bindings: &WorthQueryInstalledApplicationValueBindingCatalog,
        target: &worth_query_execution_lineage::facade::primary_graph::invariant_projection::WorthQueryInvariantRelation<Schema, Relation, From, To>,
        field: Field,
        value: ApplicationEncodedScalarValue<Field::Binding>,
    ) -> Result<(), WorthQueryApplicationAttemptDenial>
    where
        Relation: OperationReads<Operation>,
        Field: RelationSelection<Entity = Relation, From = From, To = To>,
        Field::WriteMarker: OperationWrites<Operation>,
    {
        let from: NativeIdentity<'_> = target.from().native_identity();
        let to = target.to().native_identity();
        // The endpoints carry the projection namespace of the reader that issued
        // them; only the one this decision read in admits them. The runtime
        // authority is a different namespace.
        let phase = self.read_set.lease.applied_qualification();
        let admitted = self
            .read_set
            .core
            .projection_authority
            .is_some_and(|authority| {
                from.local_to(authority, phase, field.from())
                    && to.local_to(authority, phase, field.to())
            });
        if !admitted {
            return Err(WorthQueryApplicationAttemptDenial::new(
                WorthQueryApplicationAttemptDenialKind::ForeignEffectTarget,
                field.identity().field(),
            ));
        }
        let edge = WorthQueryApplicationObservedRelation {
            relation_id: target.relation_id(),
            from: from.entity_id,
            to: to.entity_id,
        };
        self.native_effects().write_relation_field(
            execution, bindings, edge, field.identity(), (field.from(), field.to()),
            worth_query_installation::facade::WorthQueryInstalledApplicationValueBinding::matches_binding::<Field::Binding>,
            value.into_foundational_value(),
        )
    }
}
