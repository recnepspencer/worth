use crate::domain_computation::primary_graph::read_observation::WorthQueryInvariantProjectionWork;
use worth_query_declaration::facade::application_query::ApplicationQueryCardinality;
pub mod applied_source;
mod cardinality;
pub mod denial;
pub mod dispatch_witness;
use cardinality::{validate_cardinality_and_limit, validate_read_cardinality};
pub mod entry_observation;
pub mod interruption;
pub use interruption::ReadInterruption;
mod kernel_capacity;
mod kernel_outcome;
pub mod live_target;
mod native_query;
mod pinning;
pub mod prepared_pair;
pub mod read_plan;
use pinning::pin_runtime_read;
pub(super) use root_selection::relation_field_indexes;
mod root_selection;
pub mod tree_materialization;
pub mod work_observation;

pub use entry_observation::{
    query_read_kernel_entries_by_root_on_this_thread_for_test,
    query_read_kernel_entries_on_this_thread_for_test,
};
pub use work_observation::OneShotReadWorkObservation;

use super::{
    projection::WorthQueryApplicationDisclosedProjectionTree,
    WorthQueryAdmittedApplicationQueryPlan,
};
pub use denial::{managed_read_denial, read_execution_denial, relational_read_denial};
pub use denial::{
    WorthQueryApplicationReadExecutionDenial, WorthQueryApplicationReadExecutionDenialKind,
};
pub use kernel_outcome::{
    complete_source_selection, project_non_live_kernel_roots, project_non_live_kernel_source,
    project_non_live_kernel_with_decode, NonLiveKernelReceiptEvidence,
    ProjectedNonLiveKernelOutcome,
};
pub use live_target::read_live_target;
use root_selection::select_bounded_roots;
pub use tree_materialization::fallible_heap;
use tree_materialization::materialize_result_tree;
use tree_materialization::{OrderedCollectionWindow, ResultTreeCollectionSelection};
use worth_relational::facade::indexes::{DerivedIndexGenerationId, RelatedEntityOrderingBoundary};

pub struct RawOneShotRows {
    pub(crate) material_source: Option<
        std::sync::Arc<
            crate::domain_computation::primary_graph::source_facts::SourceFactsAllocation,
        >,
    >,
    pub(crate) rows: WorthQueryApplicationDisclosedProjectionTree,
    pub(crate) source_footprints: Vec<super::observed_source::WorthQueryObservedSourceFootprint>,
    pub(crate) result_set_source:
        Option<std::sync::Arc<super::observed_source::WorthQueryObservedRootSelection>>,
    pub(crate) examined_candidates: usize,
    pub(crate) predicate_work_units: usize,
    pub(crate) predicate_index_generation:
        Option<worth_relational::facade::indexes::DerivedIndexGenerationId>,
    pub(crate) target_identity_index_generation: Option<DerivedIndexGenerationId>,
    pub(crate) projected_records: usize,
    pub(crate) projected_fields: usize,
    pub(crate) reads: WorthQueryInvariantProjectionWork,
    pub(crate) root_path_steps: Option<std::sync::Arc<super::access_receipt::RootPathReadEvidence>>,
    pub(crate) ordering_comparisons: usize,
    pub(crate) ordered_index_generation: Option<DerivedIndexGenerationId>,
    pub(crate) ordered_index_entries_examined: usize,
    pub(crate) next_boundary: Option<RelatedEntityOrderingBoundary>,
    pub(crate) has_more: bool,
    pub(crate) actual_work: usize,
    pub(crate) window_progress: Option<super::root_window::WorthQueryApplicationRootWindowProgress>,
    pub(crate) row_projected_bytes: Vec<usize>,
    pub(crate) root_window_request: Option<super::root_window::WorthQueryApplicationRootWindow>,
    pub(crate) window_boundaries: Vec<super::root_window::WorthQueryApplicationRootWindowBoundary>,
}

pub struct RawNonLiveKernelOutcome {
    pub(crate) raw: RawOneShotRows,
    /// The persistent names of the materialized rows' records, when the
    /// read's projection asked for them and the name index answered.
    pub(crate) persistent_names: Option<worth_query_execution_naming::facade::ObservedEntityNames>,
}

pub struct RawLiveKernelOutcome {
    pub(crate) raw: RawOneShotRows,
}

pub fn read_bounded_root_rows<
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

    spent: Option<&OneShotReadWorkObservation<'_>>,
) -> Result<RawNonLiveKernelOutcome, WorthQueryApplicationReadExecutionDenial> {
    let read = read_plan::ReadPlan::of(plan);
    read_bounded_plan_rows(
        runtime,
        execution,
        graph,
        &read,
        spent,
        ReadInterruption::Query(plan.controls.request_scope()),
    )
}

pub fn read_bounded_plan_rows(
    runtime: &worth_relational::facade::runtime::RelationalRuntime,
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    graph: &crate::domain_computation::primary_graph::WorthQueryPrimaryGraphLayout,
    read: &read_plan::ReadPlan<'_>,
    spent: Option<&OneShotReadWorkObservation<'_>>,
    interruption: ReadInterruption<'_>,
) -> Result<RawNonLiveKernelOutcome, WorthQueryApplicationReadExecutionDenial> {
    let pinned = pin_runtime_read(
        runtime,
        execution,
        graph,
        read,
        &[],
        WorthQueryApplicationReadExecutionDenialKind::PredicateIndexUnavailable,
    )?;
    read_prepared_root_rows(&pinned, execution, graph, read, spent, interruption)
}

pub fn read_prepared_root_rows(
    runtime: &worth_relational::facade::runtime::RelationalPinnedRead,
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    graph: &crate::domain_computation::primary_graph::WorthQueryPrimaryGraphLayout,
    plan: &read_plan::ReadPlan<'_>,

    spent: Option<&OneShotReadWorkObservation<'_>>,

    interruption: ReadInterruption<'_>,
) -> Result<RawNonLiveKernelOutcome, WorthQueryApplicationReadExecutionDenial> {
    entry_observation::record_kernel_entry(plan.root);
    let contract = plan.contract;
    let mut selection =
        select_bounded_roots(runtime, execution, graph, plan, true, spent, interruption)?;
    let window = match plan.root_window {
        Some(window) => Some(select_root_window_roots(
            runtime,
            execution,
            graph,
            plan,
            &mut selection,
            window,
            spent,
            interruption,
        )?),
        None => {
            validate_read_cardinality(contract.cardinality(), selection.candidates.len(), plan)?;
            None
        }
    };
    let roots = window
        .as_ref()
        .map_or(selection.candidates.as_slice(), |window| &window.roots);
    let (tree, row_projected_bytes, truncated_by_bytes) = if let (
        Some(req_window),
        Some(max_bytes),
    ) = (
        plan.root_window,
        plan.root_window
            .and_then(super::root_window::WorthQueryApplicationRootWindow::max_projected_bytes),
    ) {
        tree_materialization::root_window::materialize_window_bounded_tree(
            execution,
            runtime,
            plan.snapshot,
            graph,
            contract,
            plan.governance,
            plan.parameters,
            roots,
            &selection.selected_predicate_sources,
            selection.root_path_source.as_ref(),
            max_bytes,
            req_window,
            interruption,
            spent,
            plan.material_source,
        )?
    } else {
        let tree = materialize_result_tree(
            execution,
            runtime,
            plan.snapshot,
            graph,
            contract,
            plan.governance,
            plan.parameters,
            roots,
            &selection.selected_predicate_sources,
            selection.root_path_source.as_ref(),
            if window.is_some() {
                ResultTreeCollectionSelection::RootWindow
            } else {
                ResultTreeCollectionSelection::Complete
            },
            interruption,
            spent,
            plan.material_source,
        )?;
        let row_bytes = if plan.root_window.is_some() {
            tree.rows
                .raw_rows()
                .iter()
                .map(|node| {
                    tree_materialization::root_window::disclosed_node_bytes(node, plan.governance)
                })
                .collect()
        } else {
            Vec::new()
        };
        (tree, row_bytes, false)
    };
    if let Some(components) = selection
        .result_set_source
        .as_ref()
        .and_then(|source| source.components.as_ref())
        && !components.matches_rows(tree.source_footprints.iter().map(|row| row.root))
    {
        return Err(read_execution_denial(
            WorthQueryApplicationReadExecutionDenialKind::TraversalUnavailable,
            plan.name,
        ));
    }
    let window_progress = match (plan.root_window, window.as_ref()) {
        (Some(req_window), Some(sel)) => {
            let returned = tree.rows.raw_rows().len();
            let last_boundary = returned
                .checked_sub(1)
                .and_then(|idx| sel.boundaries.get(idx).cloned());
            let has_more_window = sel.has_more_after_width || truncated_by_bytes;
            let next = if has_more_window {
                last_boundary.clone()
            } else {
                None
            };
            Some(req_window.report(
                *contract.digest().bytes(),
                plan.request_binding_digest,
                plan.snapshot.version_id(),
                returned,
                sel.started_at_beginning,
                sel.resume_anchor_proof,
                last_boundary,
                next,
            ))
        }
        _ => None,
    };
    let window_boundaries = window
        .as_ref()
        .map(|sel| {
            let returned = tree.rows.raw_rows().len().min(sel.boundaries.len());
            sel.boundaries[..returned].to_vec()
        })
        .unwrap_or_default();
    let (window_reads, window_comparisons, window_work) = window.map_or_else(
        || (WorthQueryInvariantProjectionWork::default(), 0, 0),
        |window| (window.reads, window.ordering_comparisons, window.work_units),
    );
    let actual_work = selection
        .work_units
        .saturating_add(tree.work_units)
        .saturating_add(window_work);
    Ok(RawNonLiveKernelOutcome {
        raw: RawOneShotRows {
            material_source: plan.material_source.cloned(),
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
            reads: selection.reads.combined(tree.reads).combined(window_reads),
            root_path_steps: selection.root_path_steps,
            ordering_comparisons: tree.ordering_comparisons.saturating_add(window_comparisons),
            ordered_index_generation: None,
            ordered_index_entries_examined: 0,
            next_boundary: None,
            has_more: false,
            actual_work,
            window_progress,
            row_projected_bytes,
            root_window_request: plan.root_window.cloned(),
            window_boundaries,
        },
        persistent_names: None,
    })
}

/// A window pages a `Many` collection, never an exact row, and is at most as
/// wide as the result ceiling.
fn select_root_window_roots(
    runtime: &worth_relational::facade::runtime::RelationalPinnedRead,
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    graph: &crate::domain_computation::primary_graph::WorthQueryPrimaryGraphLayout,
    plan: &read_plan::ReadPlan<'_>,
    selection: &mut root_selection::BoundedRootSelection,
    window: &super::root_window::WorthQueryApplicationRootWindow,
    spent: Option<&OneShotReadWorkObservation<'_>>,
    interruption: ReadInterruption<'_>,
) -> Result<
    tree_materialization::root_window::RootWindowSelection,
    WorthQueryApplicationReadExecutionDenial,
> {
    // Orbit (anchor-forward) and component (whole-set metadata) selections
    // are not windowable; the request layer refuses them first.
    if plan.contract.orbit().is_some() || plan.contract.component_selection().is_some() {
        return Err(read_execution_denial(
            WorthQueryApplicationReadExecutionDenialKind::TraversalUnavailable,
            plan.name,
        ));
    }
    if plan.contract.cardinality() != ApplicationQueryCardinality::Many {
        return Err(read_execution_denial(
            WorthQueryApplicationReadExecutionDenialKind::CardinalityMismatch,
            plan.name,
        ));
    }
    if window.width().get() > plan.maximum_result_count {
        return Err(read_execution_denial(
            WorthQueryApplicationReadExecutionDenialKind::ResultLimitExceeded,
            plan.name,
        ));
    }
    let (window, witness) = tree_materialization::root_window::select_root_window(
        execution,
        runtime,
        plan.snapshot,
        graph,
        plan.contract,
        plan.governance,
        &plan.request_binding_digest,
        &selection.candidates,
        window,
        interruption,
        spent,
    )?;
    let mut work = root_selection::RootSelectionWork::new(interruption, spent);
    work.work_units = selection.work_units;
    selection.record_native_witness(execution, graph, plan, &witness, &mut work, "root")?;
    selection.work_units = work.work_units;
    Ok(window)
}

pub mod continuation_page;
pub mod persistent_names;
pub use continuation_page::read_continuation_page;

pub use tree_materialization::validate_relation_cardinality;

mod court_doors_for_test;
