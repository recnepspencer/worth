use worth_query_admission::facade::application_query::WorthQueryAdmittedApplicationQueryParameters;
use worth_query_declaration::facade::application_query::{
    ApplicationQueryCardinality, ApplicationQueryResultTraversalDirection,
};
use worth_query_installation::facade::{
    WorthQueryInstalledGraphReadContract, WorthQueryInstalledGraphRelation,
};

use super::{
    ActiveResultTreeCollectionSelection, ResultTreeWork, WorthQueryApplicationProjectionNode,
    WorthQueryApplicationReadExecutionDenial,
};
use crate::domain_computation::primary_graph::application_query::read_execution::{
    read_execution_denial, WorthQueryApplicationReadExecutionDenialKind,
};

mod omitted_relation;
mod ordered;
mod payload;
mod related_rows;
mod targeted;
pub use omitted_relation::advance_omitted_relation;
use ordered::attach_ordered_relation;
use related_rows::attach_related_rows;
use targeted::attach_targeted_relation;

#[allow(clippy::too_many_arguments)]
pub fn attach_relation(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    read: &crate::domain_computation::primary_graph::application_query::read_execution::tree_materialization::read_basis::ResultTreeRead<'_>,
    projection: &worth_relational::facade::runtime::VisibilityProjectionView,
    graph: &crate::domain_computation::primary_graph::WorthQueryPrimaryGraphLayout,
    contract: &WorthQueryInstalledGraphReadContract,
    governance: &crate::domain_computation::primary_graph::application_query::disclosure::WorthQueryApplicationQueryGovernance,
    parameters: &WorthQueryAdmittedApplicationQueryParameters,
    relation: &WorthQueryInstalledGraphRelation,
    parents: &mut [WorthQueryApplicationProjectionNode],
    work: &mut ResultTreeWork,
    collection_selection: &mut ActiveResultTreeCollectionSelection,
) -> Result<(), WorthQueryApplicationReadExecutionDenial> {
    let layout = graph
        .relation(relation.relation())
        .filter(|layout| {
            graph.entity_kind(relation.from()) == Some(layout.from)
                && graph.entity_kind(relation.to()) == Some(layout.to)
        })
        .ok_or_else(|| traversal_denial(relation.result_path()))?;
    let direction = match relation.direction() {
        ApplicationQueryResultTraversalDirection::Forward => {
            worth_relational::facade::runtime::RelationalAdjacencyDirection::Outgoing
        }
        ApplicationQueryResultTraversalDirection::Reverse => {
            worth_relational::facade::runtime::RelationalAdjacencyDirection::Incoming
        }
    };
    let specialized = match collection_selection {
        ActiveResultTreeCollectionSelection::Ordered(window) => window
            .request
            .as_ref()
            .is_some_and(|request| request.collection_path == relation.result_path()),
        ActiveResultTreeCollectionSelection::Targeted(target) => {
            target.collection_path == relation.result_path()
        }
        ActiveResultTreeCollectionSelection::Complete => false,
    };
    if specialized {
        for parent in parents.iter() {
            super::read_witnesses::capture_adjacency(
                execution,
                projection,
                parent.entity_id(),
                layout.kind,
                direction,
                relation.result_path(),
                work,
            )?;
        }
    }
    match collection_selection {
        ActiveResultTreeCollectionSelection::Ordered(window)
            if window
                .request
                .as_ref()
                .is_some_and(|request| request.collection_path == relation.result_path()) =>
        {
            return attach_ordered_relation(
                execution, read, projection, graph, contract, governance, parameters, relation,
                parents, work, window,
            );
        }
        ActiveResultTreeCollectionSelection::Targeted(target)
            if target.collection_path == relation.result_path() =>
        {
            return attach_targeted_relation(
                execution, read, projection, graph, contract, governance, parameters, relation,
                parents, work, target,
            );
        }
        ActiveResultTreeCollectionSelection::Complete
        | ActiveResultTreeCollectionSelection::Ordered(_)
        | ActiveResultTreeCollectionSelection::Targeted(_) => {}
    }
    attach_related_rows(
        execution,
        read,
        graph,
        contract,
        governance,
        parameters,
        relation,
        layout.kind,
        parents,
        work,
        collection_selection,
    )
}

pub fn validate_relation_cardinality(
    relation: &WorthQueryInstalledGraphRelation,
    count: usize,
) -> Result<(), WorthQueryApplicationReadExecutionDenial> {
    let valid = match relation.cardinality() {
        ApplicationQueryCardinality::OptionalOne => count <= 1,
        ApplicationQueryCardinality::ExactlyOne => count == 1,
        ApplicationQueryCardinality::Many => true,
    };
    if valid {
        Ok(())
    } else {
        Err(read_execution_denial(
            WorthQueryApplicationReadExecutionDenialKind::CardinalityMismatch,
            relation.result_path(),
        ))
    }
}

fn traversal_denial(subject: impl Into<String>) -> WorthQueryApplicationReadExecutionDenial {
    read_execution_denial(
        WorthQueryApplicationReadExecutionDenialKind::TraversalUnavailable,
        subject,
    )
}

fn work_limit_denial(subject: impl Into<String>) -> WorthQueryApplicationReadExecutionDenial {
    read_execution_denial(
        WorthQueryApplicationReadExecutionDenialKind::WorkLimitExceeded,
        subject,
    )
}
