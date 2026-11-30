//! Directory readmission retires gesture forks left unsettled by the previous process.
use worth_query_declaration::facade::application_schema::ApplicationSchema;
use worth_query_execution::facade::{
    application_contribution::WorthQueryBootstrapAdvancementPhase,
    primary_graph::WorthQueryPrimaryGraphApplicationRuntime,
};

/// Best effort. A fork that cannot close now stays unsettled for a later reopen.
pub(super) fn retire_unsettled_gestures<Schema: ApplicationSchema>(
    bootstrap: &WorthQueryBootstrapAdvancementPhase<'_>,
    graph: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
) {
    let _ = graph.with_bootstrap_handed_off_advancement(bootstrap, true, |phase| {
        let Ok(gestures) = graph.branches().unsettled_workspace_gestures(&phase) else {
            return;
        };
        let serving = graph.current_world();
        for branch in gestures {
            if branch != serving {
                let _ = graph.on_branch(branch).close(&phase);
            }
        }
    });
}
