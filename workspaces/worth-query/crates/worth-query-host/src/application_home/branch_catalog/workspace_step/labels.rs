//! The undo steps a Home records as commits land: a labelled commit, and an
//! adopted modal group.
use worth_execution::ExecutionAllocationPolicy;
use worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope;
use worth_query_declaration::facade::application_schema::ApplicationSchema;
use worth_query_execution::facade::application_contribution::WorthQueryAdvancementPhase;
use worth_query_execution::facade::application_home_integration::{
    home_branch_observation, observe_workspace_step,
};
use worth_query_execution::facade::primary_graph::WorthQueryPrimaryGraphApplicationRuntime;
use worth_query_execution::facade::product::WorthQueryProductBranchReadIdentity;
use worth_runtime_world::facade::CompositeCommitIdentity;
/// A step label is validated by the Home's branch custody, its one owner.
pub(crate) use worth_store_application::HomeUndoStepLabel;
use worth_store_application::{HomeBranchCustody, HomeUndoStep};

use crate::application_home::{fresh_preview_scope, WorthQueryApplicationHome};
use crate::program::InstallableProgram;
use crate::session::WorthQueryHostSession;

/// Record `label` as the undo step of `commit`, one commit back to its first
/// parent. The commit stands whatever this does: a step that could not be
/// recorded undoes unlabelled. Answers whether it was recorded.
pub(crate) fn record_step_label<P: InstallableProgram>(
    session: &WorthQueryHostSession<'_, P::Schema, P>,
    commit: &CompositeCommitIdentity,
    label: HomeUndoStepLabel,
) -> bool {
    let scope = session.fresh_scope();
    let Ok(lease) = session.open_lease(&scope) else {
        return false;
    };
    let graph = session.home.graph_runtime();
    let custody = session.home.environments().branch_custody();
    let policy = ExecutionAllocationPolicy::Execution(&lease);
    recorded(graph, custody, &scope, policy, |phase| {
        let head = home_branch_observation(graph, session.branch()).ok()?;
        let observed = match head.selected_commit() == commit {
            true => head,
            false => observe_workspace_step(graph, phase, &head, commit.ordinal()).ok()?,
        };
        Some(HomeUndoStep {
            branch: observed.lifecycle_incarnation().ordinal(),
            commit: commit.ordinal(),
            base: observed.parent_commit()?.ordinal(),
            label: Some(label),
        })
    })
}

/// Record an adopted modal group as one undo step, from the adopted `tip`
/// back to the head the group was forked from, labelled as the group was.
/// The group is a new commit from that head, so the source branch's redo
/// tip, if the branch was rewound, is released. A group that changed nothing
/// is no step. The adoption stands whatever this does: unrecorded, its
/// commits undo one by one.
pub(crate) fn record_adopted_group<S: ApplicationSchema, P>(
    home: &WorthQueryApplicationHome<S, P>,
    source: &WorthQueryProductBranchReadIdentity,
    tip: &CompositeCommitIdentity,
    label: &str,
) {
    let source_branch = source.lifecycle_incarnation().ordinal();
    let custody = home.environments.branch_custody();
    let scope = fresh_preview_scope(home.graph_runtime().runtime_clock().admission_clock());
    let base = source.selected_commit().ordinal();
    let graph = home.graph_runtime();
    let _ = graph.with_funded_application_completion(
        &scope,
        ExecutionAllocationPolicy::SystemAllocation,
        |phase| {
            let execution = phase
                .checked_execution_request_for(graph.product_runtime())
                .ok()?;
            let _ = custody.release_redo_tip(&execution, source_branch);
            let adopted = home_branch_observation(graph, home.active_branch()).ok()?;
            if tip.ordinal() <= base || adopted.selected_commit() != tip {
                return None;
            }
            let step = HomeUndoStep {
                branch: adopted.lifecycle_incarnation().ordinal(),
                commit: tip.ordinal(),
                base,
                label: HomeUndoStepLabel::new(label).ok(),
            };
            custody.record_undo_step(&execution, step).ok()
        },
    );
}

fn recorded<S: ApplicationSchema>(
    graph: &WorthQueryPrimaryGraphApplicationRuntime<S>,
    custody: &HomeBranchCustody,
    scope: &WorthQueryRequestScope,
    policy: ExecutionAllocationPolicy<'_, '_>,
    step: impl FnOnce(&WorthQueryAdvancementPhase<'_>) -> Option<HomeUndoStep>,
) -> bool {
    graph
        .with_funded_application_completion(scope, policy, |phase| {
            let execution = phase
                .checked_execution_request_for(graph.product_runtime())
                .ok()?;
            let step = step(&phase)?;
            custody.record_undo_step(&execution, step).ok()
        })
        .ok()
        .flatten()
        .is_some()
}
