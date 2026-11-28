//! Query admission and source custody for Native's collection predicates.
use super::super::native_query;
use super::{
    read_execution_denial, BoundedRootSelection, OneShotReadWorkObservation, ReadPlan,
    RootSelectionWork, WorthQueryApplicationReadExecutionDenial,
    WorthQueryApplicationReadExecutionDenialKind,
};
use crate::domain_computation::primary_graph::{
    source_facts::SourceFactsAllocation, WorthQueryPrimaryGraphLayout,
};
use worth_execution::ExecutionRequest;
use worth_relational::facade::runtime::{
    QueryCollectionScope, RelationalPinnedRead, RelationalQueryPlan,
};

mod admission;
mod indexed_relation;
pub(in crate::domain_computation::primary_graph::application_query) use indexed_relation::relation_field_indexes;

/// Continue after structural selection on the very same immutable pin.
#[allow(clippy::too_many_arguments)]
pub fn narrow_selected_roots<ReadIdentity>(
    runtime: &RelationalPinnedRead<ReadIdentity>,
    execution: &ExecutionRequest<'_, '_>,
    graph: &WorthQueryPrimaryGraphLayout,
    plan: &ReadPlan<'_>,
    mut selection: BoundedRootSelection,
    spent: Option<&OneShotReadWorkObservation<'_>>,
    interruption: super::super::ReadInterruption<'_>,
) -> Result<BoundedRootSelection, WorthQueryApplicationReadExecutionDenial> {
    let contract = plan.contract;
    if contract.where_filter().is_none()
        && contract.related_predicates().is_empty()
        && (contract.root_paths().is_empty() || contract.predicates().is_empty())
    {
        return Ok(selection);
    }
    let subject = if contract.where_filter().is_some() {
        "where_filter"
    } else if let Some(related) = contract.related_predicates().first() {
        related.relation()
    } else {
        contract.predicates()[0].field().2
    };
    let stop = |cause| super::super::relational_read_denial(cause, subject);
    let mut work = RootSelectionWork::new(interruption, spent);
    work.work_units = selection.work_units;
    work.checkpoint(subject)?;
    let kind = graph.entity_kind(contract.root_entity()).ok_or_else(|| {
        read_execution_denial(
            WorthQueryApplicationReadExecutionDenialKind::ProjectionUnavailable,
            subject,
        )
    })?;
    let admission = admission::PredicateAdmission { plan, graph };
    let predicate = admission.root()?;
    let related = contract
        .related_predicates()
        .iter()
        .filter(|term| indexed_relation::field(term).is_none())
        .map(|term| admission.related(term))
        .collect::<Result<Vec<_>, _>>()?;
    let indexed =
        indexed_relation::narrow(runtime, execution, &admission, &mut selection, &mut work)?;
    if related.is_empty()
        && contract.where_filter().is_none()
        && (contract.root_paths().is_empty() || contract.predicates().is_empty())
    {
        selection.retain_indexed_relations(indexed, execution, plan.name)?;
        selection.predicate_work_units = selection
            .predicate_work_units
            .saturating_add(work.predicate_work_units);
        selection.work_units = work.work_units;
        return Ok(selection);
    }
    let scope = QueryCollectionScope {
        candidates: &selection.candidates,
        kind,
        predicate,
        related: &related,
    };
    let result = native_query::execute(
        subject,
        |admit_work| {
            runtime.execute_query_plan(
                RelationalQueryPlan {
                    scope,
                    ordering: None,
                    window: None,
                    admit_work: Some(admit_work),
                },
                execution,
            )
        },
        |units| {
            work.checkpoint(subject)?;
            work.charge_residual_filter(units, subject)
        },
    )?;
    selection.reads.record_fields(result.field_reads);
    selection
        .reads
        .record_adjacencies(result.adjacency_lists, result.relation_reads);
    selection.record_native_witness(execution, graph, plan, &result.witness, &mut work, subject)?;
    selection.retain_indexed_relations(indexed, execution, subject)?;
    let allocation = SourceFactsAllocation::open(execution).map_err(stop)?;
    allocation
        .claim_slice::<worth_relational::facade::identity::EntityId>(execution, result.rows().len())
        .map_err(stop)?;
    let mut candidates = Vec::new();
    candidates.try_reserve_exact(result.rows().len()).map_err(|_| stop(worth_relational::facade::transactions::RelationalExecutionDenialCause::AllocationFailed))?;
    candidates.extend(result.rows().map(|row| row.entity));
    if let Some(sources) = selection.root_path_source.as_mut() {
        sources.retain(|root, _| candidates.binary_search(root).is_ok());
    }
    selection.candidates = candidates;
    selection.examined_candidates = selection
        .examined_candidates
        .saturating_add(result.examined_candidates);
    selection.predicate_work_units = selection
        .predicate_work_units
        .saturating_add(work.predicate_work_units);
    selection.work_units = work.work_units;
    Ok(selection)
}
