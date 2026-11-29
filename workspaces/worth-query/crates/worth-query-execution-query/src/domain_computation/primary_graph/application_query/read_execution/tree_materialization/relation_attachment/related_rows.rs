//! Projection of the filtered, ordered edge occurrences selected by Relational.
use std::cell::RefCell;

use worth_execution::ExecutionRequest;
use worth_query_admission::facade::application_query::WorthQueryAdmittedApplicationQueryParameters;
use worth_query_declaration::facade::application_query::ApplicationQueryResultTraversalDirection;
use worth_query_installation::facade::{
    WorthQueryInstalledGraphReadContract, WorthQueryInstalledGraphRelation,
};
use worth_relational::facade::{
    identity::{EntityId, KindId},
    runtime::{RelatedQueryAdmission, RelationalAdjacencyDirection, RelationalRelatedQueryPlan},
    transactions::RelationalExecutionDenialCause as Cause,
};

use super::super::super::native_query;
use super::super::relation_distribution::distribute_relation_rows;
use super::super::relation_occurrence::{attach_occurrences, RelationProjectionTarget};
use super::super::relation_target_filter::admit_target;
use super::super::{
    allocate_result_vector, project_nodes, projection_denial, ActiveResultTreeCollectionSelection,
    AdmittedOrdering, ResultTreeRead, ResultTreeWork, WorthQueryApplicationProjectionNode,
    WorthQueryApplicationReadExecutionDenial as Denial,
};
use super::validate_relation_cardinality;
use crate::domain_computation::primary_graph::{
    application_query::disclosure::WorthQueryApplicationQueryGovernance,
    WorthQueryPrimaryGraphLayout,
};

#[allow(clippy::too_many_arguments)]
pub(super) fn attach_related_rows(
    execution: &ExecutionRequest<'_, '_>,
    read: &ResultTreeRead<'_>,
    graph: &WorthQueryPrimaryGraphLayout,
    contract: &WorthQueryInstalledGraphReadContract,
    governance: &WorthQueryApplicationQueryGovernance,
    parameters: &WorthQueryAdmittedApplicationQueryParameters,
    relation: &WorthQueryInstalledGraphRelation,
    relation_kind: KindId,
    parents: &mut [WorthQueryApplicationProjectionNode],
    work: &mut ResultTreeWork,
    collection_selection: &mut ActiveResultTreeCollectionSelection,
) -> Result<(), Denial> {
    let subject = relation.result_path();
    let kind = graph
        .entity_kind(relation.child_entity())
        .ok_or_else(|| projection_denial(subject))?;
    let direction = match relation.direction() {
        ApplicationQueryResultTraversalDirection::Forward => RelationalAdjacencyDirection::Outgoing,
        ApplicationQueryResultTraversalDirection::Reverse => RelationalAdjacencyDirection::Incoming,
    };
    let ordering = AdmittedOrdering::new(contract, governance, subject)?;
    work.material_slots::<usize>(parents.len())?;
    work.material_slots::<usize>(parents.len())?;
    let mut counts = allocate_result_vector(parents.len(), subject)?;
    let mut predicate_counts = allocate_result_vector(parents.len(), subject)?;
    let mut predicate_sources = Vec::new();
    let mut selected_targets = Vec::new();
    let mut selected_anchors = Vec::new();
    let predicate = admit_target(graph, governance, parameters, relation, kind)?;
    let has_predicate = relation.predicate().is_some();
    for parent in parents.iter() {
        let prior = predicate_sources.len();
        let order = (!ordering.terms().is_empty()).then(|| ordering.collection_ordering());
        let shared_work = RefCell::new(&mut *work);
        let mut refused = None;
        let result = native_query::execute(
            subject,
            |admit_work| {
                read.execute_related_collection(
                    execution,
                    RelationalRelatedQueryPlan {
                        anchor: parent.entity_id(),
                        relation_kind,
                        direction,
                        kind,
                        predicate: &predicate,
                        ordering: order,
                        admit_work: Some(admit_work),
                        admit_read: &mut |admission| {
                            admit_stream_read(
                                &mut shared_work.borrow_mut(),
                                &mut predicate_sources,
                                admission,
                                subject,
                            )
                            .map_err(|cause| {
                                refused = Some(cause);
                                Cause::WorkExhausted
                            })
                        },
                    },
                )
            },
            |units| {
                if has_predicate {
                    shared_work
                        .borrow_mut()
                        .charge_relation_predicate(units, subject)
                } else {
                    shared_work
                        .borrow_mut()
                        .charge_traversal_work(units as u64, subject)
                }
            },
        )
        .map_err(|cause| refused.unwrap_or(cause))?;
        super::super::read_witnesses::capture_plan(&result.witness, subject, work)?;
        work.reads.record_fields(result.field_reads);
        work.reads
            .record_adjacencies(result.adjacency_lists, result.relation_reads);
        work.ordering_comparisons = work
            .ordering_comparisons
            .saturating_add(result.ordering_comparisons);
        let count = result.rows().len();
        validate_relation_cardinality(relation, count)?;
        counts.push(count);
        predicate_counts.push(predicate_sources.len() - prior);
        for (relation, entity) in result.rows() {
            work.material_next(&mut selected_targets)?;
            selected_targets.push(RelationProjectionTarget { entity, relation });
            work.material_next(&mut selected_anchors)?;
            selected_anchors.push(parent.entity_id());
        }
    }

    let child_ids = work.collect_material(
        selected_targets.len(),
        selected_targets.iter().map(|target| target.entity),
        subject,
    )?;
    let mut children = project_nodes(
        execution,
        read,
        &read.projection,
        graph,
        contract,
        governance,
        parameters,
        Some(relation.result_path_identity()),
        subject,
        relation.child_entity(),
        &child_ids,
        work,
        collection_selection,
    )?;
    attach_occurrences(&mut children, &selected_targets, subject, work)?;
    super::payload::attach(execution, &read.projection, graph, contract, governance,
        relation, relation_kind, &mut children, &selected_targets, &selected_anchors, work)?;
    distribute_relation_rows(
        parents,
        relation,
        counts,
        children,
        work,
        predicate_counts,
        predicate_sources,
    )
}

fn admit_stream_read(
    work: &mut ResultTreeWork,
    predicate_sources: &mut Vec<EntityId>,
    admission: RelatedQueryAdmission,
    subject: &str,
) -> Result<(), Denial> {
    match admission {
        RelatedQueryAdmission::IteratorBytes(bytes) => {
            work.check_transient_window_bytes(bytes, subject)
        }
        RelatedQueryAdmission::Candidate(entity) => {
            work.charge_window_bytes(size_of::<EntityId>(), subject)?;
            work.material_next(predicate_sources)?;
            predicate_sources.push(entity);
            Ok(())
        }
        RelatedQueryAdmission::Selected => {
            work.charge_window_bytes(size_of::<RelationProjectionTarget>(), subject)
        }
    }
}
