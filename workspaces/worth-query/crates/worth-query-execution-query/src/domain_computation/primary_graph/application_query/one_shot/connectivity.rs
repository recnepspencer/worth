//! Connectivity over an installed, admitted, complete self-relation projection.
use super::super::{
    disclosure::WorthQueryApplicationQueryGovernance,
    projection::WorthQueryApplicationDisclosedProjectionTree,
};
use super::*;
use crate::domain_computation::primary_graph::application_query::read_execution::{
    connectivity::{read_rooted_walk, RootedWalk},
    read_execution_denial,
    read_plan::ReadPlan,
    relational_read_denial, ReadInterruption,
    WorthQueryApplicationReadExecutionDenial as ReadDenial,
    WorthQueryApplicationReadExecutionDenialKind as ReadKind,
};
use worth_query_declaration::facade::application_query::{
    ApplicationQueryCardinality, ApplicationQueryObservableInfluence,
    ApplicationQueryResultTraversalDirection, RelationDirection,
};
use worth_query_execution_runtime::facade::request_execution::phase_custody::execution_request_for;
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
    /// SourceFacts for the complete selection of the inspected graph.
    pub observation: super::super::WorthQueryObservedResultSet<Query>,
    /// Per-vertex SourceFacts carry adjacency revisions, including empty lists.
    pub vertex_observations: Vec<super::super::WorthQueryObservedSource<Query>>,
}

impl<Schema: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    pub fn execute_application_connectivity<Query, Parameters, Row, Principal, Identity, Scope>(
        &self,
        phase: &worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase<'_>,
        mut plan: WorthQueryAdmittedApplicationQueryPlan<
            '_,
            Schema,
            Query,
            Parameters,
            Row,
            Principal,
            Identity,
            Scope,
        >,
        relation_slot: &str,
        selection: SelectedConnectivityRequest,
        budget: ConnectivityInspectionBudget,
    ) -> Result<WorthQueryConnectivityRead<Query>, WorthQueryApplicationOneShotDenial>
    where
        Row: WorthQueryApplicationProjection<Schema, Query>,
    {
        let name = plan.query.name();
        let execution = execution_request_for(phase, &self.product_runtime).map_err(|_| {
            denial(
                WorthQueryApplicationOneShotDenialKind::ForeignPlan,
                name,
                name,
            )
        })?;
        validate_one_shot_plan(&execution, self, &plan)?;
        refresh_governed_authorization(&execution, self, &mut plan)
            .map_err(|cause| map_authorized_read_denial(cause, name))?;
        let ((raw, connectivity), authorization, proof) =
            execute_authorized_read(&execution, self, &plan, |runtime, layout, plan| {
                if plan.root_window.is_some() {
                    return Err(read_execution_denial(ReadKind::ProjectionUnavailable, name));
                }
                let relation =
                    admit_relation(plan.query.read_graph(), &plan.governance, relation_slot)?;
                let rooted = match selection {
                    SelectedConnectivityRequest::BoundedRelationWalk { root, limits }
                    | SelectedConnectivityRequest::DirectedClosure { root, limits } => {
                        read_rooted_walk(
                            runtime,
                            &execution,
                            layout,
                            &ReadPlan::of(plan),
                            relation,
                            RootedWalk {
                                root,
                                limits,
                                budget: &budget,
                            },
                            ReadInterruption::Query(plan.controls.request_scope()),
                        )?
                    }
                    _ => None,
                };
                let mut raw = match rooted {
                    Some(raw) => raw,
                    None => read_bounded_root_rows(runtime, &execution, layout, plan, None)?,
                };
                if raw.raw.has_more {
                    return Err(read_execution_denial(ReadKind::ResultLimitExceeded, name));
                }
                let connectivity = inspect_projection(
                    runtime,
                    &execution,
                    &raw.raw.rows,
                    relation,
                    selection,
                    budget,
                )?;
                if Row::NAME_REQUIREMENT.reads_names() {
                    observe_persistent_names(
                        runtime,
                        &execution,
                        plan,
                        &mut raw,
                        Row::NAME_REQUIREMENT.reads_groups(),
                    );
                }
                Ok((raw, connectivity))
            })
            .map_err(|cause| map_authorized_read_denial(cause, name))?;
        let result = finalize_one_shot(&execution, self, plan, raw, authorization, proof)?;
        let (_, vertex_observations, observation, _) = result.into_whole_result_parts();
        Ok(WorthQueryConnectivityRead {
            connectivity,
            observation,
            vertex_observations,
        })
    }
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
