use super::*;

pub fn read_continuation_page<
    Schema,
    Query,
    Parameters,
    QueryResult,
    Principal,
    PrincipalIdentity,
    Scope,
>(
    runtime: &worth_relational::facade::runtime::RelationalRuntime,
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    graph: &crate::domain_computation::primary_graph::WorthQueryPrimaryGraphLayout,
    plan: &WorthQueryAdmittedApplicationQueryPlan<
        '_,
        Schema,
        Query,
        Parameters,
        QueryResult,
        Principal,
        PrincipalIdentity,
        Scope,
    >,
    after: Option<RelatedEntityOrderingBoundary>,
) -> Result<RawNonLiveKernelOutcome, WorthQueryApplicationReadExecutionDenial> {
    let contract = plan.query.read_family_binding().planning_contract();
    let continuation = plan.query.continuation().ok_or_else(|| {
        read_execution_denial(
            WorthQueryApplicationReadExecutionDenialKind::ContinuationIndexUnavailable,
            plan.query.name(),
        )
    })?;
    let index_id = plan.continuation_index_id.ok_or_else(|| {
        read_execution_denial(
            WorthQueryApplicationReadExecutionDenialKind::ContinuationIndexUnavailable,
            plan.query.name(),
        )
    })?;
    let pinned = pin_runtime_read(
        runtime,
        execution,
        graph,
        &read_plan::ReadPlan::of(plan),
        &[index_id],
        WorthQueryApplicationReadExecutionDenialKind::ContinuationIndexUnavailable,
        None,
    )?;
    let runtime = &pinned;
    let (selection, _) = select_bounded_roots(
        runtime,
        execution,
        graph,
        &read_plan::ReadPlan::of(plan),
        false,
        None,
        ReadInterruption::Query(plan.controls.request_scope()),
    )?;
    validate_cardinality_and_limit(contract.cardinality(), selection.candidates.len(), plan)?;
    let tree = materialize_result_tree(
        execution,
        runtime,
        plan.basis.snapshot_handle(),
        graph,
        contract,
        &plan.governance,
        &plan.parameters,
        &selection.candidates,
        &selection.selected_predicate_sources,
        selection.root_path_source.as_ref(),
        ResultTreeCollectionSelection::Ordered(OrderedCollectionWindow {
            snapshot: plan.basis.snapshot_handle().clone(),
            collection_path: continuation.collection_path().to_string(),
            index_id,
            expected_generation: plan
                .continuation_state
                .as_ref()
                .map(|state| state.expected_generation),
            after,
            page_width: plan.controls.maximum_result_count().get(),
        }),
        ReadInterruption::Query(plan.controls.request_scope()),
        None,
        None,
    )?;
    let actual_work = selection.work_units.saturating_add(tree.work_units);

    let progress = tree.continuation.ok_or_else(|| {
        read_execution_denial(
            WorthQueryApplicationReadExecutionDenialKind::ContinuationIndexUnavailable,
            continuation.collection_path(),
        )
    })?;

    Ok(RawNonLiveKernelOutcome {
        raw: RawOneShotRows {
            material_source: None,
            rows: tree.rows,
            source_footprints: tree.source_footprints,
            result_set_source: selection.result_set_source,
            examined_candidates: selection.examined_candidates,
            predicate_work_units: selection
                .predicate_work_units
                .saturating_add(tree.relation_predicate_work_units),
            predicate_index_generation: selection.predicate_index_generation,
            target_identity_index_generation: None,
            projected_records: tree.projected_records,
            projected_fields: tree.projected_fields,
            reads: selection.reads.combined(tree.reads),
            root_path_steps: selection.root_path_steps,
            ordering_comparisons: tree
                .ordering_comparisons
                .saturating_add(selection.ordering_comparisons),
            ordered_index_generation: Some(progress.generation_id),
            ordered_index_entries_examined: tree.ordered_index_entries_examined,
            next_boundary: progress.next_boundary,
            has_more: progress.has_more,
            actual_work,
            window_progress: None,
            row_projected_bytes: Vec::new(),
            root_window_request: None,
            window_boundaries: Vec::new(),
        },
        persistent_names: None,
    })
}
