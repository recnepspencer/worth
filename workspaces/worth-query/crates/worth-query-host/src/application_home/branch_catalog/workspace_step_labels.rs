//! Labelled commits and redo custody retired by root adoption.
use worth_query_declaration::facade::application_schema::ApplicationSchema;
use worth_query_execution::facade::application_contribution::WorthQueryAdvancementPhase;
use worth_query_execution::facade::application_home_integration::{
    home_branch_observation, observe_workspace_step,
};
use worth_store_application::{HomeUndoStep, HomeUndoStepLabel};

use crate::session::WorthQueryHostSession;

/// Settle undo custody before the advancement releases its commit pulse.
pub(crate) fn settle_commit<S: ApplicationSchema, P>(
    session: &WorthQueryHostSession<'_, S, P>,
    phase: &WorthQueryAdvancementPhase<'_>,
    receipt: &worth_query_execution::facade::primary_graph::WorthQueryApplicationCommitReceipt,
    label: Option<HomeUndoStepLabel>,
) {
    let graph = session.home.graph_runtime();
    let Ok(execution) = phase.checked_execution_request_for(graph.product_runtime()) else {
        return;
    };
    let custody = session.home.environments().branch_custody();
    let publication = receipt.committed_product_publication();
    let branch = publication.product_incarnation().ordinal();
    let commit = publication.composite_commit().ordinal();
    let _ = custody.release_superseded_redo_tip(&execution, branch, commit);
    if let Some(label) = label {
        let record = || {
            let head = home_branch_observation(graph, session.branch()).ok()?;
            let observed = if head.selected_commit().ordinal() == commit {
                head
            } else {
                observe_workspace_step(graph, phase, &head, commit).ok()?
            };
            custody
                .record_undo_step(
                    &execution,
                    HomeUndoStep {
                        branch,
                        commit,
                        base: observed.parent_commit()?.ordinal(),
                        label: Some(label),
                    },
                )
                .ok()
        };
        record();
    }
}
