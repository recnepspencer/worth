//! Bind the typed writer to the current decision's exact edge field.
use super::*;
use worth_execution::ExecutionRequest;
use worth_query_declaration::facade::application_schema::{
    fragment::RelationSelection, ApplicationEncodedScalarValue, OperationReads, OperationWrites,
};
use worth_query_execution_lineage::facade::{
    ports::InvariantEntityIdentityInternalPort as _,
    primary_graph::application_attempt::WorthQueryApplicationObservedRelation,
};
use worth_query_installation::facade::WorthQueryInstalledApplicationValueBindingCatalog;
use worth_relational::facade::runtime::RelationalAppliedCandidateReadQualification as ReadQualification;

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
        let from = target.from().native_identity();
        let to = target.to().native_identity();
        // An endpoint's authority is its reader's projection namespace, which the
        // reader checked when it observed this edge's field; the edge is then
        // bound to that observation in the sealed read set below. This attempt
        // has no projection authority of its own to compare it with, and its
        // runtime authority is another namespace.
        let phase = self.read_set.lease.applied_qualification();
        let local = |name: &str, read_at: Option<ReadQualification>, entity: &str| {
            name == entity && read_at.is_none_or(|read_at| Some(read_at) == phase)
        };
        if !local(from.entity.as_ref(), from.phase, field.from())
            || !local(to.entity.as_ref(), to.phase, field.to())
        {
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
