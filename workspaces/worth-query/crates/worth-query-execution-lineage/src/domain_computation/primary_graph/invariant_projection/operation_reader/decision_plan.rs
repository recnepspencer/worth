pub mod denial;
pub use denial::{
    WorthQueryInvariantDecisionPlanDenial, WorthQueryInvariantDecisionPlanDenialKind,
};
use worth_query_declaration::facade::application_schema::ApplicationFieldBindingLocus;
pub mod orbit;
use worth_query_installation::facade::{
    ApplicationEntityRef, ApplicationOperationDecisionReadTarget,
    ApplicationReadableScalarValueBinding, ApplicationRelationRef, ApplicationSchema,
    OperationReads,
};

use worth_relational::facade::identity::EntityId;

use super::super::relation_identity::type_relations;
use super::decision_reads::DecisionReadOutcome;
use super::WorthQueryApplicationOperationInvariantProjectionReader;
use worth_query_declaration::facade::application_schema::RelationDirection;
pub mod indexed_selection;
pub use indexed_selection::resolution_denial;
pub mod prepared_selection;
pub use prepared_selection::WorthQueryPreparedEntitySelection;
pub mod body_requirement;
pub mod body_retirement;
pub mod body_selection;
pub mod field_presence;
pub mod native_decision;
pub mod operation_body;
pub mod owned_children;
pub mod predecode_admission;
mod relation_field;
pub(super) mod settled_reads;
pub mod signed_evidence;
pub mod structural_walk;
use crate::domain_computation::application_contract_admission::graph_reads_admit_target;
use crate::domain_computation::primary_graph::{
    application_attempt::{WorthQueryApplicationAdjacencyDirection, WorthQueryApplicationFactKey},
    WorthQueryApplicationInvariantProjectionReader, WorthQueryInvariantEntityIdentity,
    WorthQueryInvariantRelation,
};
use worth_query_execution_contracts::facade::WorthQueryInvariantProjectionTraversalDenial;

impl<'reader, 'runtime, Schema, Operation, const MUTABLE: bool>
    WorthQueryApplicationOperationInvariantProjectionReader<
        'reader,
        'runtime,
        Schema,
        Operation,
        MUTABLE,
    >
where
    Schema: ApplicationSchema,
{
    #[inline(always)]
    pub fn require_decision_entity<Entity>(
        &mut self,
        identity: &WorthQueryInvariantEntityIdentity<Schema, Entity>,
        entity: ApplicationEntityRef<Schema, Entity>,
    ) -> Result<(), WorthQueryInvariantDecisionPlanDenial>
    where
        Entity: OperationReads<Operation>,
    {
        self.require_named_decision_entity(identity, entity.name())
    }

    #[inline(always)]
    pub(super) fn require_named_decision_entity<Entity>(
        &mut self,
        identity: &WorthQueryInvariantEntityIdentity<Schema, Entity>,
        entity: &str,
    ) -> Result<(), WorthQueryInvariantDecisionPlanDenial> {
        self.native_decision()
            .observe_entity(identity.native_identity(), entity)
    }

    #[inline(always)]
    pub fn decision_field<Entity, Aspect, Field, Value>(
        &mut self,

        identity: &WorthQueryInvariantEntityIdentity<Schema, Entity>,
        field: Field,
    ) -> Result<Option<Value>, WorthQueryInvariantDecisionPlanDenial>
    where
        Field: worth_query_declaration::facade::application_schema::fragment::RecordSelection<
            Entity = Entity,
            Aspect = Aspect,
            Value = Value,
        >,
        Field::Binding: ApplicationReadableScalarValueBinding,
    {
        let _execution = self.reader.execution;
        self.require_decision_field(identity, field)?;
        Ok(self.reader.field(identity, field))
    }

    #[inline(always)]
    pub fn decision_relations_from<Relation, From, To>(
        &mut self,

        relation: ApplicationRelationRef<Schema, Relation, From, To>,
        from: &WorthQueryInvariantEntityIdentity<Schema, From>,
    ) -> Result<
        Vec<WorthQueryInvariantRelation<Schema, Relation, From, To>>,
        WorthQueryInvariantProjectionTraversalDenial,
    >
    where
        Relation: OperationReads<Operation>,
    {
        Ok(type_relations(native_decision::decision_relations(
            self.reader.native_read(),
            self.admitted_contracts.as_deref(),
            self.source_query,
            self.decision_facts,
            (relation.name(), relation.from(), relation.to()),
            from.native_identity(),
            RelationDirection::Forward,
        )?))
    }

    #[inline(always)]
    pub fn decision_relations_to<Relation, From, To>(
        &mut self,

        relation: ApplicationRelationRef<Schema, Relation, From, To>,
        to: &WorthQueryInvariantEntityIdentity<Schema, To>,
    ) -> Result<
        Vec<WorthQueryInvariantRelation<Schema, Relation, From, To>>,
        WorthQueryInvariantProjectionTraversalDenial,
    >
    where
        Relation: OperationReads<Operation>,
    {
        Ok(type_relations(native_decision::decision_relations(
            self.reader.native_read(),
            self.admitted_contracts.as_deref(),
            self.source_query,
            self.decision_facts,
            (relation.name(), relation.from(), relation.to()),
            to.native_identity(),
            RelationDirection::Reverse,
        )?))
    }

    /// Runs one adjacency read and records its fact whatever the read
    /// returned, so no early return skips the recording. A read that failed
    /// is recorded as failed: whoever swallows the failure has an outcome its
    /// fact does not hold, and the projection seals nothing.
    pub(crate) fn recorded_adjacency<Relations, Cause>(
        &mut self,
        target: &ApplicationOperationDecisionReadTarget,
        anchor: EntityId,
        direction: WorthQueryApplicationAdjacencyDirection,
        read: impl FnOnce(
            &mut WorthQueryApplicationInvariantProjectionReader<'runtime, Schema>,
        ) -> Result<Relations, Cause>,
    ) -> Result<Relations, Cause> {
        let before = self.reader.work_budget;
        let relations = read(self.reader);
        record_adjacency(
            self.decision_facts,
            target_relation_name(target),
            anchor,
            direction,
            self.reader
                .work_budget
                .adjacency_recomparison_limit_since(before),
            relations.is_ok(),
        );
        relations
    }

    #[inline(always)]
    pub fn require_decision_field<Entity, Aspect, Field, Value>(
        &mut self,
        identity: &WorthQueryInvariantEntityIdentity<Schema, Entity>,
        field: Field,
    ) -> Result<(), WorthQueryInvariantDecisionPlanDenial>
    where
        Field: worth_query_declaration::facade::application_schema::fragment::RecordSelection<
            Entity = Entity,
            Aspect = Aspect,
            Value = Value,
        >,
        Field::Binding: ApplicationReadableScalarValueBinding,
    {
        self.native_decision()
            .require_field(identity.native_identity(), field.identity())
    }

    pub fn require_decision_relation<Relation, From, To>(
        &mut self,
        relation: ApplicationRelationRef<Schema, Relation, From, To>,
        from: &WorthQueryInvariantEntityIdentity<Schema, From>,
        to: &WorthQueryInvariantEntityIdentity<Schema, To>,
    ) -> Result<(), WorthQueryInvariantDecisionPlanDenial>
    where
        Relation: OperationReads<Operation>,
    {
        let target = relation_target(relation.name(), relation.from(), relation.to());
        self.admit_decision_target(&target)?;
        settled_reads::admit_entity(self.source_query, relation.from(), from.entity_id)?;
        settled_reads::admit_entity(self.source_query, relation.to(), to.entity_id)?;
        if !self.reader.identity_is_local(from, relation.from())
            || !self.reader.identity_is_local(to, relation.to())
        {
            return Err(WorthQueryInvariantDecisionPlanDenial::new(
                WorthQueryInvariantDecisionPlanDenialKind::ForeignIdentity,
                relation.name(),
            ));
        }
        self.decision_facts.record(
            WorthQueryApplicationFactKey::Relation {
                relation: relation.name().to_string(),
                from: from.entity_id,
                to: to.entity_id,
            },
            DecisionReadOutcome::Observed,
        );
        Ok(())
    }

    pub fn admit_decision_target(
        &self,
        target: &ApplicationOperationDecisionReadTarget,
    ) -> Result<(), WorthQueryInvariantDecisionPlanDenial> {
        native_decision::admit_value_target(
            self.admitted_contracts.as_deref(),
            self.source_query,
            target,
        )
    }
}

impl<Schema: ApplicationSchema, Operation>
    WorthQueryApplicationOperationInvariantProjectionReader<'_, '_, Schema, Operation>
{
    /// Issue a target and record the pre-images of its declared readable writes.
    pub(in crate::domain_computation::primary_graph::invariant_projection) fn decision_write_target<
        Entity,
    >(
        &mut self,
        identity: &WorthQueryInvariantEntityIdentity<Schema, Entity>,
    ) -> Result<
        crate::domain_computation::primary_graph::WorthQueryInvariantMutationTarget<Schema, Entity>,
        WorthQueryInvariantProjectionTraversalDenial,
    > {
        let target = self.admitted_mutation_target(identity)?;
        self.native_decision()
            .observe_declared_writes(identity.native_identity())
            .map_err(|denial| decision_traversal_denial(&denial))?;
        Ok(target)
    }
}

fn relation_target(name: &str, from: &str, to: &str) -> ApplicationOperationDecisionReadTarget {
    ApplicationOperationDecisionReadTarget::Relation {
        relation: name.to_owned(),
        from: from.to_owned(),
        to: to.to_owned(),
    }
}

fn decision_traversal_denial(
    denial: &WorthQueryInvariantDecisionPlanDenial,
) -> WorthQueryInvariantProjectionTraversalDenial {
    WorthQueryInvariantProjectionTraversalDenial::new(
        worth_query_execution_contracts::facade::WorthQueryInvariantProjectionTraversalDenialKind::UndeclaredDecisionTarget,
        denial.subject(),
    )
}

fn record_adjacency(
    facts: &mut super::DecisionReads,
    relation: &str,
    anchor: EntityId,
    direction: WorthQueryApplicationAdjacencyDirection,
    maximum_work_units: usize,
    observed: bool,
) {
    facts.record(
        WorthQueryApplicationFactKey::Adjacency {
            relation: relation.to_owned(),
            anchor,
            direction,
            maximum_work_units,
        },
        if observed {
            DecisionReadOutcome::Observed
        } else {
            DecisionReadOutcome::Failed
        },
    );
}

fn target_relation_name(target: &ApplicationOperationDecisionReadTarget) -> &str {
    match target {
        ApplicationOperationDecisionReadTarget::Relation { relation, .. } => relation,
        _ => unreachable!("recorded adjacency requires a relation target"),
    }
}
