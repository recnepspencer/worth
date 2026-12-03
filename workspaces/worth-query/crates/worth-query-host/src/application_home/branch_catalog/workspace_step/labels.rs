//! Labelled commits and redo custody retired by root adoption.
use worth_execution::ExecutionAllocationPolicy;
use worth_query_declaration::facade::application_schema::ApplicationSchema;
use worth_query_execution::facade::application_contribution::WorthQueryAdvancementPhase;
use worth_query_execution::facade::application_home_integration::{
    home_branch_observation, observe_workspace_step,
};
use worth_runtime_world::facade::CompositeCommitIdentity;
/// A step label is validated by the Home's branch custody, its one owner.
pub(crate) use worth_store_application::HomeUndoStepLabel;
use worth_store_application::{HomeRedoTip, HomeUndoStep};

use crate::application_home::{fresh_preview_scope, WorthQueryApplicationHome};
use crate::session::WorthQueryHostSession;

/// Record `label` as the undo step of `commit`, one commit back to its first
/// parent. The commit stands whatever this does: a step that could not be
/// recorded undoes unlabelled. Answers whether it was recorded.
pub(crate) fn record_step_label<S: ApplicationSchema, P>(
    session: &WorthQueryHostSession<'_, S, P>,
    commit: &CompositeCommitIdentity,
    label: HomeUndoStepLabel,
) -> bool {
    let scope = session.fresh_scope();
    let Ok(lease) = session.open_lease(&scope) else {
        return false;
    };
    let graph = session.home.graph_runtime();
    let policy = ExecutionAllocationPolicy::Execution(&lease);
    graph
        .with_funded_application_completion(&scope, policy, |phase| {
            record_step_label_in_phase(session, &phase, commit, label)
        })
        .unwrap_or(false)
}

/// Record a committed envelope's label before its advancement signals the watch.
pub(crate) fn record_step_label_in_phase<S: ApplicationSchema, P>(
    session: &WorthQueryHostSession<'_, S, P>,
    phase: &WorthQueryAdvancementPhase<'_>,
    commit: &CompositeCommitIdentity,
    label: HomeUndoStepLabel,
) -> bool {
    let graph = session.home.graph_runtime();
    let custody = session.home.environments().branch_custody();
    let record = || {
        let execution = phase
            .checked_execution_request_for(graph.product_runtime())
            .ok()?;
        let head = home_branch_observation(graph, session.branch()).ok()?;
        let observed = if head.selected_commit() == commit {
            head
        } else {
            observe_workspace_step(graph, phase, &head, commit.ordinal()).ok()?
        };
        let step = HomeUndoStep {
            branch: observed.lifecycle_incarnation().ordinal(),
            commit: commit.ordinal(),
            base: observed.parent_commit()?.ordinal(),
            label: Some(label),
        };
        custody.record_undo_step(&execution, step).ok()
    };
    record().is_some()
}

/// An adopted group supersedes the source branch's earlier redo history.
pub(crate) fn release_adopted_redo_tip<S: ApplicationSchema, P>(
    home: &WorthQueryApplicationHome<S, P>,
    source_branch: u64,
    observed_tip: HomeRedoTip,
) {
    let custody = home.environments.branch_custody();
    let graph = home.graph_runtime();
    let scope = fresh_preview_scope(graph.runtime_clock().admission_clock());
    let _ = graph.with_funded_application_completion(
        &scope,
        ExecutionAllocationPolicy::SystemAllocation,
        |phase| {
            let execution = phase
                .checked_execution_request_for(graph.product_runtime())
                .ok()?;
            custody
                .release_observed_redo_tip(&execution, source_branch, observed_tip)
                .ok()
        },
    );
}
