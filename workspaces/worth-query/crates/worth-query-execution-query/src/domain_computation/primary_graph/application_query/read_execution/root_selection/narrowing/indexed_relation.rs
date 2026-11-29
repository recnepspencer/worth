//! Admit and execute edge equality on the same Native root as residual filters.
use super::{admission::PredicateAdmission, BoundedRootSelection, RootSelectionWork};
use crate::domain_computation::primary_graph::{
    application_query::read_execution::{
        read_execution_denial, relational_read_denial,
        WorthQueryApplicationReadExecutionDenial as Denial,
        WorthQueryApplicationReadExecutionDenialKind as Kind,
    },
    source_facts::indexed_relation::IndexedRelationObservation,
    WorthQueryPrimaryGraphLayout,
};
use std::sync::Arc;
use worth_execution::ExecutionRequest;
use worth_query_declaration::facade::application_query::{
    ApplicationQueryObservableInfluence::RowPresence, ApplicationQueryRelatedPolarity,
};
use worth_query_installation::facade::{
    WorthQueryInstalledGraphReadContract, WorthQueryInstalledRelatedPredicate,
    WorthQueryInstalledRelatedTargetPredicate,
};
use worth_relational::facade::{
    indexes::DerivedIndexId,
    runtime::{QueryRelatedPolarity, QueryRelationFieldPredicate, QueryRelationFieldWitness},
    transactions::RelationalExecutionDenialCause as Cause,
};

pub(super) fn field(
    related: &WorthQueryInstalledRelatedPredicate,
) -> Option<&WorthQueryInstalledRelatedTargetPredicate> {
    related
        .target_predicates()
        .iter()
        .find(|field| field.is_relation_field())
}

pub(in crate::domain_computation::primary_graph::application_query) fn relation_field_indexes<
    'a,
>(
    layout: &'a WorthQueryPrimaryGraphLayout,
    contract: &'a WorthQueryInstalledGraphReadContract,
) -> impl Iterator<Item = DerivedIndexId> + 'a {
    contract.related_predicates().iter().filter_map(|related| {
        let (owner, aspect, field) = field(related)?.field();
        layout.relation_equality_index(owner, aspect, field)
    })
}

pub(super) fn admit<'a>(
    admission: &PredicateAdmission<'a, '_>,
    related: &'a WorthQueryInstalledRelatedPredicate,
    predicate: &'a WorthQueryInstalledRelatedTargetPredicate,
) -> Result<QueryRelationFieldPredicate<'a>, Denial> {
    let field = predicate.field();
    let graph = admission.graph;
    let governance = admission.plan.governance;
    let unavailable = || read_execution_denial(Kind::ProjectionUnavailable, field.2);
    let unindexed = || read_execution_denial(Kind::PredicateIndexUnavailable, field.2);
    if !governance.admit_internal_relation(
        (related.relation(), related.from(), related.to()),
        related.direction(),
        RowPresence,
    ) {
        return Err(unavailable());
    }
    let permission = governance
        .admit_internal_projection(field, predicate.field_key(), RowPresence)
        .ok_or_else(unavailable)?;
    let locator = graph
        .relation_field_locator(field.0, field.1, field.2)
        .ok_or_else(unindexed)?;
    if !permission.admits_locator(locator) {
        return Err(unavailable());
    }
    let kind = graph
        .relation(related.relation())
        .ok_or_else(unindexed)?
        .kind;
    let target_kind = graph
        .entity_kind(related.target_entity())
        .ok_or_else(unindexed)?;
    let index = graph
        .relation_equality_index(field.0, field.1, field.2)
        .ok_or_else(unindexed)?;
    Ok(QueryRelationFieldPredicate {
        index,
        relation_kind: kind,
        locator,
        expected: admission.expected(predicate.expected())?,
        direction: related.direction(),
        target_kind,
        max_related: related.max_related(),
        target: admission.related_target(related)?,
        polarity: match related.polarity() {
            ApplicationQueryRelatedPolarity::Exists => QueryRelatedPolarity::Exists,
            ApplicationQueryRelatedPolarity::Absent => QueryRelatedPolarity::NotExists,
        },
    })
}

impl BoundedRootSelection {
    pub(super) fn retain_indexed_relations(
        &mut self,
        witnesses: Vec<QueryRelationFieldWitness>,
        execution: &ExecutionRequest<'_, '_>,
        work: &mut RootSelectionWork<'_>,
        subject: &str,
    ) -> Result<(), Denial> {
        for witness in &witnesses {
            self.predicate_index_generation = witness
                .answer()
                .generation()
                .or(self.predicate_index_generation);
        }
        if witnesses.is_empty() || self.result_set_source.is_none() {
            return Ok(());
        }
        let source = self
            .result_set_source
            .as_mut()
            .and_then(Arc::get_mut)
            .ok_or_else(|| read_execution_denial(Kind::ProjectionUnavailable, subject))?;
        let stop = |cause| relational_read_denial(cause, subject);
        if let Some(allocation) = &source.allocation {
            allocation
                .claim_slice::<Arc<IndexedRelationObservation>>(execution, witnesses.len())
                .map_err(stop)?;
        }
        let mut observations = Vec::new();
        observations
            .try_reserve_exact(witnesses.len())
            .map_err(|_| stop(Cause::AllocationFailed))?;
        for witness in witnesses {
            let mut denial = None;
            let observation =
                IndexedRelationObservation::from_query_plan(execution, witness, |units| {
                    work.checkpoint(subject)
                        .and_then(|()| work.charge_residual_filter(units, subject))
                        .map_err(|cause| {
                            denial = Some(cause);
                            Cause::WorkExhausted
                        })
                })
                .map_err(|cause| denial.unwrap_or_else(|| stop(cause)))?;
            observations.push(observation);
        }
        source.retain_indexed_relations(observations);
        Ok(())
    }
}
