//! Query admission and source custody for Native's collection predicates.
use super::super::{native_query, tree_materialization::AdmittedOrdering};
use super::window::{AdmittedRootWindow, RootWindowSelection};
use super::{
    read_execution_denial, BoundedRootSelection, OneShotReadWorkObservation, ReadPlan,
    RootSelectionWork, WorthQueryApplicationReadExecutionDenial,
    WorthQueryApplicationReadExecutionDenialKind,
};
use crate::domain_computation::primary_graph::{
    application_query::managed_index::CandidateOrder, source_facts::SourceFactsAllocation,
    WorthQueryPrimaryGraphLayout,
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
) -> Result<
    (BoundedRootSelection, Option<RootWindowSelection>),
    WorthQueryApplicationReadExecutionDenial,
> {
    let contract = plan.contract;
    let ranked = plan
        .managed_rows
        .is_some_and(|rows| rows.order == CandidateOrder::Bm25)
        || plan
            .applied_managed_rows
            .is_some_and(|rows| rows.order == CandidateOrder::Bm25);
    let has_root_predicate = contract.where_filter().is_some()
        || (!contract.root_paths().is_empty() && !contract.predicates().is_empty());
    let root_order = plan.root_window.is_some()
        || contract
            .ordering()
            .iter()
            .any(|term| term.collection_path() == "root");
    let ordering = root_order
        .then(|| AdmittedOrdering::new(contract, plan.governance, "root"))
        .transpose()?;
    if !root_order && !has_root_predicate && contract.related_predicates().is_empty() {
        return Ok((selection, None));
    }
    let subject = if contract.where_filter().is_some() {
        "where_filter"
    } else if let Some(related) = contract.related_predicates().first() {
        related.relation()
    } else if has_root_predicate {
        contract.predicates()[0].field().2
    } else {
        "root"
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
    let mut related = Vec::new();
    let mut relation_fields = Vec::new();
    for term in contract.related_predicates() {
        if let Some(field) = indexed_relation::field(term) {
            relation_fields.push(indexed_relation::admit(&admission, term, field)?);
        } else {
            related.push(admission.related(term)?);
        }
    }
    let has_predicates = has_root_predicate || !contract.related_predicates().is_empty();
    let order_rows =
        plan.root_window.is_some() || (root_order && !ranked && selection.candidates.len() > 1);
    if !order_rows && !has_predicates {
        return Ok((selection, None));
    }
    let window = plan
        .root_window
        .zip(ordering.as_ref())
        .map(|(window, ordering)| AdmittedRootWindow::new(plan, window, ordering))
        .transpose()?;
    let scope = QueryCollectionScope {
        candidates: &selection.candidates,
        kind,
        predicate,
        related: &related,
        relation_fields: &relation_fields,
    };
    let mut result = native_query::execute(
        subject,
        |admit_work| {
            runtime.execute_query_plan(
                RelationalQueryPlan {
                    scope,
                    ordering: ordering
                        .as_ref()
                        .filter(|_| order_rows)
                        .map(AdmittedOrdering::collection_ordering),
                    window: window.as_ref().map(AdmittedRootWindow::page),
                    admit_work: Some(admit_work),
                },
                execution,
            )
        },
        |units| {
            work.checkpoint(subject)?;
            if has_predicates {
                work.charge_residual_filter(units, subject)
            } else {
                work.charge_source_copy(units, subject)
            }
        },
    )?;
    selection.reads.record_fields(result.field_reads);
    selection
        .reads
        .record_adjacencies(result.adjacency_lists, result.relation_reads);
    if has_predicates || (contract.orbit().is_none() && contract.component_selection().is_none()) {
        selection.record_native_witness(
            execution,
            graph,
            plan,
            &result.witness,
            &mut work,
            subject,
        )?;
    }
    selection.retain_indexed_relations(
        result.witness.take_relation_fields(),
        execution,
        &mut work,
        subject,
    )?;
    let allocation = SourceFactsAllocation::open(execution).map_err(stop)?;
    allocation
        .claim_slice::<worth_relational::facade::identity::EntityId>(execution, result.rows().len())
        .map_err(stop)?;
    let mut candidates = Vec::new();
    candidates.try_reserve_exact(result.rows().len()).map_err(|_| stop(worth_relational::facade::transactions::RelationalExecutionDenialCause::AllocationFailed))?;
    candidates.extend(result.rows().map(|row| row.entity));
    if !order_rows && let Some(sources) = selection.root_path_source.as_mut() {
        if ranked {
            let mut retained = result.positions().peekable();
            for (position, root) in selection.candidates.iter().enumerate() {
                if retained.next_if_eq(&position).is_none() {
                    sources.remove(root);
                }
            }
        } else {
            sources.retain(|root, _| candidates.binary_search(root).is_ok());
        }
    }
    selection.candidates = candidates;
    selection.ordering_comparisons = result.ordering_comparisons;
    selection.examined_candidates = selection
        .examined_candidates
        .saturating_add(result.examined_candidates);
    selection.predicate_work_units = selection
        .predicate_work_units
        .saturating_add(work.predicate_work_units);
    selection.work_units = work.work_units;
    let page = window
        .zip(ordering.as_ref())
        .map(|(window, ordering)| window.complete(ordering, &result));
    Ok((selection, page))
}
