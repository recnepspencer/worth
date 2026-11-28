//! Chooses one keyset window of a selected root set before materialization,
//! and optionally materializes its roots incrementally under an exact
//! projected-byte ceiling so oversized rows refuse before decoding `QueryResult`.
use super::*;
use crate::domain_computation::primary_graph::application_query::root_window::{
    compute_resume_anchor_proof, RootWindowAfter, WorthQueryApplicationRootWindow,
    WorthQueryApplicationRootWindowBoundary,
};
use worth_relational::facade::runtime::QueryPlanWitness;

/// The roots of one window, their per-root boundaries, and the work spent choosing them.
pub struct RootWindowSelection {
    pub roots: Vec<EntityId>,
    pub boundaries: Vec<WorthQueryApplicationRootWindowBoundary>,
    pub has_more_after_width: bool,
    pub started_at_beginning: bool,
    pub resume_anchor_proof: Option<[u8; 32]>,
    pub reads: WorthQueryInvariantProjectionWork,
    pub ordering_comparisons: usize,
    pub work_units: usize,
}

#[allow(clippy::too_many_arguments)]
pub fn select_root_window(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    runtime: &worth_relational::facade::runtime::RelationalPinnedRead,
    snapshot: &worth_relational::facade::snapshots::SnapshotHandle,
    graph: &crate::domain_computation::primary_graph::WorthQueryPrimaryGraphLayout,
    contract: &WorthQueryInstalledGraphReadContract,
    governance: &crate::domain_computation::primary_graph::application_query::disclosure::WorthQueryApplicationQueryGovernance,
    request_binding_digest: &[u8; 32],
    root_ids: &[EntityId],
    window: &WorthQueryApplicationRootWindow,
    interruption: super::super::ReadInterruption<'_>,
    spent: Option<&OneShotReadWorkObservation<'_>>,
) -> Result<(RootWindowSelection, QueryPlanWitness), WorthQueryApplicationReadExecutionDenial> {
    let read = ResultTreeRead::committed(runtime, snapshot)
        .ok_or_else(|| projection_denial(contract.root_entity()))?;
    let mut work = ResultTreeWork::new(interruption, spent, *execution, None);
    use worth_relational::facade::runtime::{KeysetCursor, QueryPageAfter, QueryPageWindow};
    let ordering =
        AdmittedOrdering::new(graph, contract, governance, "root", contract.root_entity())?;
    let cursor = match window.after_position() {
        Some(RootWindowAfter::Boundary(boundary)) => {
            let values = ordering
                .terms()
                .iter()
                .map(|term| {
                    boundary
                        .ordering
                        .iter()
                        .find(|(slot, _)| slot.as_ref() == term.slot_type())
                        .map(|(_, value)| value.clone())
                        .ok_or_else(|| projection_denial(term.result_path()))
                })
                .collect::<Result<_, _>>()?;
            Some(KeysetCursor {
                values,
                entity: boundary.root,
            })
        }
        _ => None,
    };
    let (after, resume_anchor_proof) = match window.after_position() {
        Some(RootWindowAfter::Boundary(_)) => (cursor.as_ref().map(QueryPageAfter::Cursor), None),
        Some(RootWindowAfter::RootEntity { root, anchor_nonce }) => (
            Some(QueryPageAfter::Entity(*root)),
            Some(compute_resume_anchor_proof(
                anchor_nonce,
                *root,
                snapshot.version_id(),
                request_binding_digest,
            )),
        ),
        None => (None, None),
    };
    let page = ordering.execute(
        execution,
        &read,
        root_ids,
        Some(QueryPageWindow {
            after,
            page_width: window.width().get(),
        }),
        &mut work,
    )?;
    let roots = page.rows().map(|row| row.entity).collect();
    let boundaries = page
        .rows()
        .map(|row| WorthQueryApplicationRootWindowBoundary {
            ordering: ordering
                .terms()
                .iter()
                .zip(&row.values)
                .map(|(term, value)| (Arc::from(term.slot_type()), value.clone()))
                .collect(),
            root: row.entity,
        })
        .collect();
    let selection = RootWindowSelection {
        roots,
        boundaries,
        has_more_after_width: page.has_more(),
        started_at_beginning: window.after_position().is_none(),
        resume_anchor_proof,
        reads: std::mem::take(&mut work.reads),
        ordering_comparisons: work.ordering_comparisons,
        work_units: work.work_units,
    };
    Ok((selection, page.witness))
}

/// Materializes `window_selection.roots` one root at a time while enforcing
/// `max_projected_bytes` against actual disclosed node byte footprints (including
/// heap strings, bytes, and nested relations), stopping BEFORE materializing
/// remaining roots once the budget would be exceeded and refusing even the first
/// row when it alone exceeds `max_projected_bytes`.
#[allow(clippy::too_many_arguments)]
pub fn materialize_window_bounded_tree(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    runtime: &worth_relational::facade::runtime::RelationalPinnedRead,
    snapshot: &worth_relational::facade::snapshots::SnapshotHandle,
    graph: &crate::domain_computation::primary_graph::WorthQueryPrimaryGraphLayout,
    contract: &WorthQueryInstalledGraphReadContract,
    governance: &crate::domain_computation::primary_graph::application_query::disclosure::WorthQueryApplicationQueryGovernance,
    parameters: &WorthQueryAdmittedApplicationQueryParameters,
    root_ids: &[EntityId],
    selected_predicate_sources: &[crate::domain_computation::primary_graph::application_query::observed_source::WorthQueryObservedFieldRevision],
    root_path_source: Option<&BTreeMap<EntityId, Arc<crate::domain_computation::primary_graph::application_query::observed_source::WorthQueryObservedRootSelection>>>,
    max_projected_bytes: usize,
    window: &WorthQueryApplicationRootWindow,
    interruption: super::super::ReadInterruption<'_>,
    spent: Option<&OneShotReadWorkObservation<'_>>,
    material_source: Option<
        &Arc<crate::domain_computation::primary_graph::source_facts::SourceFactsAllocation>,
    >,
) -> Result<
    (MaterializedApplicationResultTree, Vec<usize>, bool),
    WorthQueryApplicationReadExecutionDenial,
> {
    let read = ResultTreeRead::committed(runtime, snapshot)
        .ok_or_else(|| projection_denial(contract.root_entity()))?;
    let mut work = ResultTreeWork::new(interruption, spent, *execution, material_source);
    work.checkpoint("root")?;
    let mut accepted_nodes = Vec::new();
    let mut row_bytes_list = Vec::new();
    let mut remaining_budget_bytes = max_projected_bytes;
    let mut truncated_by_bytes = false;

    for &root_id in root_ids {
        let mut selection =
            ActiveResultTreeCollectionSelection::new(ResultTreeCollectionSelection::Complete);
        work.set_window_budget(remaining_budget_bytes);
        let projected = project_nodes(
            execution,
            &read,
            &read.projection,
            graph,
            contract,
            governance,
            parameters,
            None,
            "root",
            contract.root_entity(),
            &[root_id],
            &mut work,
            &mut selection,
        );
        let charged_bytes = work.window_charged_bytes();
        let exceeded_requested = work.window_budget_exceeded();
        work.clear_window_budget();
        let mut single = match projected {
            Ok(nodes) => nodes,
            Err(denial) => {
                if let Some(requested_bytes) = exceeded_requested {
                    if accepted_nodes.is_empty() {
                        window.report_oversized_row(requested_bytes);
                        return Err(denial);
                    }
                    truncated_by_bytes = true;
                    break;
                }
                return Err(denial);
            }
        };
        let Some(node) = single.pop() else {
            return Err(projection_denial(contract.root_entity()));
        };
        let row_bytes = disclosed_node_bytes(&node, governance).max(charged_bytes);
        if row_bytes > remaining_budget_bytes {
            if accepted_nodes.is_empty() {
                window.report_oversized_row(row_bytes);
                return Err(read_execution_denial(
                    WorthQueryApplicationReadExecutionDenialKind::ResultBufferLimitExceeded,
                    contract.root_entity(),
                ));
            }
            truncated_by_bytes = true;
            break;
        }
        remaining_budget_bytes = remaining_budget_bytes.saturating_sub(row_bytes);
        row_bytes_list.push(row_bytes);
        accepted_nodes.push(node);
    }

    let source_footprints = source_footprint::collect_source_footprints(
        execution,
        &read.projection,
        graph,
        contract,
        governance,
        &accepted_nodes,
        selected_predicate_sources,
        root_path_source,
        &mut work,
        material_source,
    )?;
    let rows =
        WorthQueryApplicationWorkingProjectionTree::new(accepted_nodes).into_disclosed(governance);
    Ok((
        MaterializedApplicationResultTree {
            rows,
            source_footprints,
            projected_records: work.projected_records,
            projected_fields: work.projected_fields,
            reads: work.reads,
            ordering_comparisons: work.ordering_comparisons,
            ordered_index_entries_examined: work.ordered_index_entries_examined,
            relation_predicate_work_units: work.relation_predicate_work_units,
            work_units: work.work_units,
            continuation: None,
        },
        row_bytes_list,
        truncated_by_bytes,
    ))
}

/// Computes the actual projected byte footprint of one node (disclosed fields +
/// disclosed nested relations, including heap string/bytes payloads).
pub fn disclosed_node_bytes(
    node: &WorthQueryApplicationProjectionNode,
    governance: &crate::domain_computation::primary_graph::application_query::disclosure::WorthQueryApplicationQueryGovernance,
) -> usize {
    node.disclosed_retained_bytes(governance)
}
