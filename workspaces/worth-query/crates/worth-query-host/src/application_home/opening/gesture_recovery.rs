//! Directory readmission retires gesture forks left unsettled by the previous process.
use worth_query_declaration::facade::application_schema::ApplicationSchema;
use worth_query_execution::facade::{
    application_contribution::WorthQueryBootstrapAdvancementPhase,
    primary_graph::WorthQueryPrimaryGraphApplicationRuntime,
};

/// An opening with none to retire advances nothing.
///
/// Best effort. A fork that cannot close now stays unsettled for a later reopen.
pub(super) fn retire_unsettled_gestures<Schema: ApplicationSchema>(
    bootstrap: &WorthQueryBootstrapAdvancementPhase<'_>,
    graph: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
) {
    let serving = graph.current_world();
    let Ok(mut gestures) = graph
        .branches()
        .recoverable_workspace_gestures(&bootstrap.execution_request())
    else {
        return;
    };
    gestures.retain(|branch| *branch != serving);
    if gestures.is_empty() {
        return;
    }
    let _ = graph.with_bootstrap_handed_off_advancement(bootstrap, true, |phase| {
        for branch in gestures {
            let _ = graph.on_branch(branch).close(&phase);
        }
    });
}
