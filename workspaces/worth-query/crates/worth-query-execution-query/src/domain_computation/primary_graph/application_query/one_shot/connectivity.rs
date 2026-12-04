//! Connectivity over an installed, admitted, complete self-relation projection.
use super::super::{
    disclosure::WorthQueryApplicationQueryGovernance,
    projection::WorthQueryApplicationDisclosedProjectionTree,
};
use super::*;
use crate::domain_computation::primary_graph::application_query::read_execution::{
    read_execution_denial, relational_read_denial,
    WorthQueryApplicationReadExecutionDenial as ReadDenial,
    WorthQueryApplicationReadExecutionDenialKind as ReadKind,
};
use worth_query_declaration::facade::application_query::{
    ApplicationQueryCardinality, ApplicationQueryObservableInfluence,
    ApplicationQueryResultTraversalDirection, RelationDirection,
};

use worth_query_installation::facade::{
    WorthQueryInstalledGraphReadContract, WorthQueryInstalledGraphRelation,
};
use worth_relational::facade::inspection::{
    ConnectivityInspectionBudget, SelectedConnectivity, SelectedConnectivityDenial,
    SelectedConnectivityRequest,
};
use worth_relational::facade::runtime::RelationalRuntime;

/// Connectivity and the original pinned Query observation of its vertices and edges.
pub struct WorthQueryConnectivityRead<Query> {
    pub connectivity: SelectedConnectivity,
    /// SourceFacts for complete vertex selection, including empty selections.
    pub observation: super::super::WorthQueryObservedResultSet<Query>,
    /// Per-vertex SourceFacts carry adjacency revisions, including empty lists.
    pub vertex_observations: Vec<super::super::WorthQueryObservedSource<Query>>,
}

fn admit_relation<'a>(
    graph: &'a WorthQueryInstalledGraphReadContract,
    governance: &WorthQueryApplicationQueryGovernance,
    slot: &str,
) -> Result<&'a WorthQueryInstalledGraphRelation, ReadDenial> {
    let root = graph.root_entity();
    let relation = graph
        .relations()
        .iter()
        .find(|relation| {
            relation.depth() == 1
                && relation.slot_type() == slot
                && relation.from() == root
                && relation.to() == root
                && relation.cardinality() == ApplicationQueryCardinality::Many
                && relation.predicate().is_none()
        })
        .ok_or_else(|| read_execution_denial(ReadKind::ProjectionUnavailable, slot))?;
    let direction = match relation.direction() {
        ApplicationQueryResultTraversalDirection::Forward => RelationDirection::Forward,
        ApplicationQueryResultTraversalDirection::Reverse => RelationDirection::Reverse,
    };
    let source = (relation.relation(), relation.from(), relation.to());
    if !governance.is_disclosed(&relation.slot_key_identity())
        || ![
            ApplicationQueryObservableInfluence::RowPresence,
            ApplicationQueryObservableInfluence::Count,
            ApplicationQueryObservableInfluence::Ordering,
        ]
        .into_iter()
        .all(|surface| governance.admit_internal_relation(source, direction, surface))
    {
        return Err(read_execution_denial(ReadKind::ProjectionUnavailable, slot));
    }
    Ok(relation)
}

fn inspect_projection(
    runtime: &RelationalRuntime,
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    rows: &WorthQueryApplicationDisclosedProjectionTree,
    relation: &WorthQueryInstalledGraphRelation,
    selection: SelectedConnectivityRequest,
    budget: ConnectivityInspectionBudget,
) -> Result<SelectedConnectivity, ReadDenial> {
    if let SelectedConnectivityRequest::Neighbors(root)
    | SelectedConnectivityRequest::BreadthFirst(root)
    | SelectedConnectivityRequest::BoundedRelationWalk { root, .. }
    | SelectedConnectivityRequest::DirectedClosure { root, .. } = selection
        && !rows.iter().any(|row| row.entity_id() == root)
    {
        return Err(read_execution_denial(
            ReadKind::ProjectionUnavailable,
            relation.slot_type(),
        ));
    }
    let slot = relation.slot_type();
    let entities = rows.raw_rows().iter().map(|row| row.entity_id());
    let edges = rows.raw_rows().iter().flat_map(|row| {
        row.relation(slot).into_iter().flat_map(move |projected| {
            projected
                .rows()
                .iter()
                .map(move |child| (row.entity_id(), child.entity_id()))
        })
    });
    runtime
        .selected_connectivity(execution, selection, entities, edges, budget)
        .map_err(|cause| match cause {
            SelectedConnectivityDenial::Execution(cause) => relational_read_denial(cause, slot),
            SelectedConnectivityDenial::Budget(_) => {
                read_execution_denial(ReadKind::WorkLimitExceeded, slot)
            }
            SelectedConnectivityDenial::RootUnavailable => {
                read_execution_denial(ReadKind::ProjectionUnavailable, slot)
            }
        })
}

mod coordination;
