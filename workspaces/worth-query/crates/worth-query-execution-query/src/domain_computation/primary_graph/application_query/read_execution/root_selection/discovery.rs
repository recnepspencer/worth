//! Root selection for discovery at an unpublished candidate.
use super::*;

/// Discovery can follow the installed root paths on the exact applied image.
pub(in super::super) fn select_applied_discovery_roots(
    runtime: &worth_relational::facade::runtime::RelationalPinnedRead<
        worth_relational::facade::runtime::RelationalAppliedCandidateReadIdentity,
    >,
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    graph: &crate::domain_computation::primary_graph::WorthQueryPrimaryGraphLayout,
    plan: &ReadPlan<'_>,
    interruption: super::super::ReadInterruption<'_>,
) -> Result<BoundedRootSelection, WorthQueryApplicationReadExecutionDenial> {
    if plan.contract.requires_row_audience() {
        return Err(path_union::traversal_denial(plan.name));
    }
    let paths = plan.contract.root_paths();
    if paths.is_empty() {
        return select_applied_source_root(runtime, execution, graph, plan, interruption);
    }
    let selection = path_union::select_projected_path_union(
        &crate::domain_computation::primary_graph::root_path_selection::RootPathReadBasis {
            execution,
            runtime,
            origin: crate::domain_computation::primary_graph::projection_read_origin::ProjectionReadOriginRef::Applied(
                runtime.candidate_identity().qualification(),
            ),
            graph,
            projection: runtime.project_candidate(),
        },
        plan,
        paths,
        true,
        None,
        interruption,
    )?;
    narrowing::narrow_selected_roots(
        runtime,
        execution,
        graph,
        plan,
        selection,
        None,
        interruption,
    )
    .map(|(selection, _)| selection)
}
