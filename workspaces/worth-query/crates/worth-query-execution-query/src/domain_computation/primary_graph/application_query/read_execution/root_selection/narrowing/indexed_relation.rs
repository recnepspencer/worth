//! Admit and execute edge equality on the same Native root as residual filters.
use super::{admission::PredicateAdmission, BoundedRootSelection, RootSelectionWork};
use crate::domain_computation::primary_graph::{
    application_query::read_execution::{
        read_execution_denial, relational_read_denial,
        WorthQueryApplicationReadExecutionDenial as Denial,
        WorthQueryApplicationReadExecutionDenialKind as Kind,
    },
    source_facts::indexed_relation::{IndexedRelationObservation, RelationFieldSelection},
    WorthQueryPrimaryGraphLayout,
};
use std::{collections::BTreeSet, sync::Arc};
use worth_execution::ExecutionRequest;
use worth_query_declaration::facade::application_query::{
    ApplicationQueryObservableInfluence::RowPresence, ApplicationQueryRelatedPolarity,
    RelationDirection,
};
use worth_query_installation::facade::{
    WorthQueryInstalledGraphReadContract, WorthQueryInstalledRelatedPredicate,
    WorthQueryInstalledRelatedTargetPredicate,
};
use worth_relational::facade::{
    identity::KindId, indexes::DerivedIndexId, read::RelationalPinnedRead,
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

pub(super) fn narrow<Phase>(
    pin: &RelationalPinnedRead<Phase>,
    execution: &ExecutionRequest<'_, '_>,
    admission: &PredicateAdmission<'_, '_>,
    selected: &mut BoundedRootSelection,
    work: &mut RootSelectionWork<'_>,
) -> Result<Vec<Arc<IndexedRelationObservation>>, Denial> {
    let clauses = admission
        .plan
        .contract
        .related_predicates()
        .iter()
        .filter_map(|related| field(related).map(|field| (related, field)));
    // Admit the complete observation cone before allowing any equality seek.
    let clauses = clauses
        .map(|(related, field)| prepare(admission, related, field))
        .collect::<Result<Vec<_>, _>>()?;

    let mut observations = Vec::new();
    for (related, clause, target_kind) in clauses {
        let subject = related.relation();
        let stop = |cause| relational_read_denial(cause, subject);
        let direction = clause.direction;
        let mut denial = None;
        let result = IndexedRelationObservation::read(
            pin,
            execution,
            clause,
            selected.candidates.iter().copied(),
            |units| {
                if let Err(cause) = work
                    .checkpoint(subject)
                    .and_then(|()| work.charge_residual_filter(units, subject))
                {
                    denial = Some(cause);
                    return Err(Cause::WorkExhausted);
                }
                Ok(())
            },
        )
        .map_err(|cause| denial.unwrap_or_else(|| stop(cause)))?;
        selected.predicate_index_generation =
            result.generation().or(selected.predicate_index_generation);
        let count = result
            .matches()
            .len()
            .checked_mul(4)
            .and_then(|n| n.checked_mul(size_of::<worth_relational::facade::identity::EntityId>()))
            .ok_or_else(|| stop(Cause::ChargedBytesOverflow))?;
        let _scratch = execution
            .reserve_retained_memory(count as u64)
            .map_err(|cause| stop(cause.into()))?;
        let mut matching = BTreeSet::new();
        for value in result.matches() {
            work.checkpoint(subject)?;
            if value.counterpart_kind != Some(target_kind) {
                continue;
            }
            matching.insert(match direction {
                RelationDirection::Forward => value.relation.source,
                RelationDirection::Reverse => value.relation.target,
            });
        }
        let exists = related.polarity() == ApplicationQueryRelatedPolarity::Exists;
        selected
            .candidates
            .retain(|candidate| matching.contains(candidate) == exists);
        if selected.result_set_source.is_some() {
            observations.push(result);
        }
    }
    if let Some(sources) = selected.root_path_source.as_mut() {
        sources.retain(|root, _| selected.candidates.binary_search(root).is_ok());
    }
    Ok(observations)
}

fn prepare<'a>(
    admission: &PredicateAdmission<'a, '_>,
    related: &'a WorthQueryInstalledRelatedPredicate,
    predicate: &'a WorthQueryInstalledRelatedTargetPredicate,
) -> Result<
    (
        &'a WorthQueryInstalledRelatedPredicate,
        RelationFieldSelection<'a>,
        KindId,
    ),
    Denial,
> {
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
    Ok((
        related,
        RelationFieldSelection {
            index,
            kind,
            locator,
            value: admission.expected(predicate.expected())?,
            direction: related.direction(),
        },
        target_kind,
    ))
}

impl BoundedRootSelection {
    pub(super) fn retain_indexed_relations(
        &mut self,
        observations: Vec<Arc<IndexedRelationObservation>>,
        execution: &ExecutionRequest<'_, '_>,
        subject: &str,
    ) -> Result<(), Denial> {
        if observations.is_empty() {
            return Ok(());
        }
        let source = self
            .result_set_source
            .as_mut()
            .and_then(Arc::get_mut)
            .ok_or_else(|| read_execution_denial(Kind::ProjectionUnavailable, subject))?;
        if let Some(allocation) = &source.allocation {
            allocation
                .claim_slice::<Arc<IndexedRelationObservation>>(execution, observations.capacity())
                .map_err(|cause| relational_read_denial(cause, subject))?;
        }
        source.retain_indexed_relations(observations);
        Ok(())
    }
}
