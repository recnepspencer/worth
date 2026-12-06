//! Reach the request scope from each admitted root on the retained truth.
use super::{
    direct_root_source, path_union, BoundedRootSelection, OneShotReadWorkObservation, ReadPlan,
    RootSelectionWork, WorthQueryApplicationReadExecutionDenial,
};
use crate::domain_computation::primary_graph::{
    application_query::row_audience::RowAudience,
    projection_read_origin::ProjectionReadOriginRef,
    root_path_selection::{RootPathReadBasis, RootPathSelectionRequest},
    WorthQueryPrimaryGraphLayout,
};
use std::collections::BTreeMap;
use worth_execution::ExecutionRequest;
use worth_query_execution_contracts::facade::RootPathOrientation;
use worth_relational::facade::runtime::RelationalPinnedRead;

pub(super) fn select(
    runtime: &RelationalPinnedRead,
    execution: &ExecutionRequest<'_, '_>,
    graph: &WorthQueryPrimaryGraphLayout,
    plan: &ReadPlan<'_>,
    audience: &RowAudience,
    spent: Option<&OneShotReadWorkObservation<'_>>,
    interruption: super::super::ReadInterruption<'_>,
) -> Result<BoundedRootSelection, WorthQueryApplicationReadExecutionDenial> {
    if plan.scope_entity == plan.contract.root_entity() && !audience.contains(plan.root) {
        return Err(super::read_execution_denial(
            super::WorthQueryApplicationReadExecutionDenialKind::ProjectionUnavailable, plan.name,
        ));
    }
    let basis = RootPathReadBasis {
        execution,
        runtime,
        origin: ProjectionReadOriginRef::Committed(runtime.snapshot()),
        graph,
        projection: runtime
            .project_snapshot(plan.snapshot)
            .ok_or_else(|| path_union::traversal_denial(plan.name))?,
    };
    let paths = plan.contract.root_paths();
    let mut work = RootSelectionWork::new(interruption, spent);
    path_union::prepare_steps(execution, paths, &mut work, plan.name)?;
    let mut sources = BTreeMap::new();
    for root in audience.roots() {
        let selected = path_union::select_paths(
            &basis,
            plan,
            &mut work,
            RootPathSelectionRequest {
                paths,
                start: root,
                orientation: RootPathOrientation::ReverseWitness {
                    required_root: plan.root,
                },
                capture_set: false,
                subject: plan.name,
                allocation: plan.material_source,
            },
        )?;
        if let Some((_, witness)) = selected.roots.into_iter().next() {
            sources.insert(root, path_union::finish_source(execution, witness)?);
        }
    }
    Ok(BoundedRootSelection {
        candidates: sources.keys().copied().collect(),
        selected_predicate_sources: Vec::new(),
        root_path_source: Some(sources),
        result_set_source: Some(direct_root_source(
            execution,
            plan.root,
            plan.material_source,
        )?),
        examined_candidates: work.predicate_records_examined,
        ordering_comparisons: 0,
        predicate_work_units: work.predicate_work_units,
        work_units: work.work_units,
        predicate_index_generation: None,
        reads: work.reads,
        root_path_steps: work.take_steps(),
    })
}
