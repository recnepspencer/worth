//! Direct and managed root selection at an unpublished candidate.
use super::*;

/// Opted-in source queries are installed as direct entity-scope reads. Their
/// actual candidate projection shares guard and result-tree evaluators with
/// the committed path, while carrying no committed index generation.
pub(in crate::domain_computation::primary_graph::application_query::read_execution) fn select_applied_source_root(
    runtime: &worth_relational::facade::runtime::RelationalPinnedRead<
        worth_relational::facade::runtime::RelationalAppliedCandidateReadIdentity,
    >,
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    graph: &crate::domain_computation::primary_graph::WorthQueryPrimaryGraphLayout,
    permission: &ReadPlan<'_>,
    interruption: super::super::ReadInterruption<'_>,
) -> Result<BoundedRootSelection, WorthQueryApplicationReadExecutionDenial> {
    let contract = permission.contract;
    if contract.requires_row_audience()
        || !contract.root_paths().is_empty()
        || contract.component_selection().is_some()
        || contract.orbit().is_some()
    {
        return Err(path_union::traversal_denial(permission.name));
    }
    let selection = select_applied_roots(runtime, execution, graph, permission, interruption)?;
    narrowing::narrow_selected_roots(
        runtime,
        execution,
        graph,
        permission,
        selection,
        None,
        interruption,
    )
    .map(|(selection, _)| selection)
}

fn select_applied_roots(
    runtime: &worth_relational::facade::runtime::RelationalPinnedRead<
        worth_relational::facade::runtime::RelationalAppliedCandidateReadIdentity,
    >,
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    graph: &crate::domain_computation::primary_graph::WorthQueryPrimaryGraphLayout,
    permission: &ReadPlan<'_>,
    interruption: super::super::ReadInterruption<'_>,
) -> Result<BoundedRootSelection, WorthQueryApplicationReadExecutionDenial> {
    let contract = permission.contract;
    if contract.managed_index_selection().is_some() {
        return managed_index::select_applied(runtime, execution, graph, permission, interruption);
    }
    if permission.applied_managed_rows.is_some() || permission.managed_rows.is_some() {
        return Err(path_union::traversal_denial(permission.name));
    }
    interruption.checkpoint(permission.name)?;
    let projection = runtime.project_candidate();
    match contract.predicates() {
        [] => Ok(BoundedRootSelection {
            candidates: vec![permission.root],
            selected_predicate_sources: Vec::new(),
            root_path_source: None,
            result_set_source: Some(direct_root_source(
                execution,
                permission.root,
                permission.material_source,
            )?),
            ordering_comparisons: 0,
            examined_candidates: 1,
            predicate_work_units: 0,
            work_units: 1,
            predicate_index_generation: None,
            reads: WorthQueryInvariantProjectionWork::default(),
            root_path_steps: None,
        }),
        predicates => select_scoped_root(
            runtime,
            &projection,
            execution,
            graph,
            permission,
            predicates,
            true,
            None,
            interruption,
        ),
    }
}
