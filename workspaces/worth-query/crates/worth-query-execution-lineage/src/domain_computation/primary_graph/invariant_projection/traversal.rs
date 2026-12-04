use super::relation_identity::type_relations;
use worth_query_declaration::facade::application_schema::RelationDirection;

use worth_query_installation::facade::ApplicationRelationRef;
use worth_query_installation::facade::ApplicationSchema;
use worth_relational::facade::runtime::VisibilityProjectionView;

use super::WorthQueryApplicationInvariantProjectionReader;
use super::WorthQueryInvariantEntityIdentity;
use super::WorthQueryInvariantRelation;
use worth_query_execution_contracts::facade::WorthQueryInvariantProjectionTraversalDenial;
use worth_query_execution_contracts::facade::WorthQueryInvariantProjectionTraversalDenialKind;

impl<Schema> WorthQueryApplicationInvariantProjectionReader<'_, Schema>
where
    Schema: ApplicationSchema,
{
    #[inline(always)]
    pub fn relations_from<Relation, From, To>(
        &mut self,

        relation: ApplicationRelationRef<Schema, Relation, From, To>,
        from: &WorthQueryInvariantEntityIdentity<Schema, From>,
    ) -> Result<
        Vec<WorthQueryInvariantRelation<Schema, Relation, From, To>>,
        WorthQueryInvariantProjectionTraversalDenial,
    > {
        Ok(type_relations(self.native_read().collect_relations(
            relation.name(),
            relation.from(),
            relation.to(),
            from.native_identity(),
            RelationDirection::Forward,
        )?))
    }

    #[inline(always)]
    pub fn relations_to<Relation, From, To>(
        &mut self,

        relation: ApplicationRelationRef<Schema, Relation, From, To>,
        to: &WorthQueryInvariantEntityIdentity<Schema, To>,
    ) -> Result<
        Vec<WorthQueryInvariantRelation<Schema, Relation, From, To>>,
        WorthQueryInvariantProjectionTraversalDenial,
    > {
        Ok(type_relations(self.native_read().collect_relations(
            relation.name(),
            relation.from(),
            relation.to(),
            to.native_identity(),
            RelationDirection::Reverse,
        )?))
    }

    pub(crate) fn admit_adjacency_list(
        &mut self,
        relation: &str,
    ) -> Result<(), WorthQueryInvariantProjectionTraversalDenial> {
        self.native_read().admit_adjacency_list(relation)
    }

    pub(crate) fn adjacency_limit_denial(
        &mut self,
        limit: worth_relational::facade::runtime::AdjacencyTruthReadLimitExceeded,
        relation: &str,
    ) -> WorthQueryInvariantProjectionTraversalDenial {
        self.native_read().adjacency_limit_denial(limit, relation)
    }

    pub fn endpoint<Entity>(
        &mut self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        entity_id: worth_relational::facade::identity::EntityId,
        expected_kind: worth_relational::facade::identity::KindId,
        entity: &str,
    ) -> Result<
        WorthQueryInvariantEntityIdentity<Schema, Entity>,
        WorthQueryInvariantProjectionTraversalDenial,
    > {
        Ok(self
            .native_read()
            .endpoint(execution, entity_id, expected_kind, entity)?
            .into_typed())
    }

    /// Reads the snapshot on its own branch root. A version alone would admit
    /// a sibling branch's commits made at older versions.
    pub fn branch_view(
        &self,
        subject: &str,
    ) -> Result<VisibilityProjectionView, WorthQueryInvariantProjectionTraversalDenial> {
        self.native
            .projection(self.snapshot)
            .ok_or_else(|| endpoint_unavailable(subject))
    }
}

pub fn foreign(relation: &str) -> WorthQueryInvariantProjectionTraversalDenial {
    WorthQueryInvariantProjectionTraversalDenial::new(
        WorthQueryInvariantProjectionTraversalDenialKind::ForeignIdentity,
        relation,
    )
}

pub fn endpoint_unavailable(subject: &str) -> WorthQueryInvariantProjectionTraversalDenial {
    WorthQueryInvariantProjectionTraversalDenial::new(
        WorthQueryInvariantProjectionTraversalDenialKind::EndpointUnavailable,
        subject,
    )
}

pub fn work_budget_exceeded(relation: &str) -> WorthQueryInvariantProjectionTraversalDenial {
    WorthQueryInvariantProjectionTraversalDenial::new(
        WorthQueryInvariantProjectionTraversalDenialKind::WorkBudgetExceeded,
        relation,
    )
}

pub mod adjacency;

mod court_doors_for_test;
