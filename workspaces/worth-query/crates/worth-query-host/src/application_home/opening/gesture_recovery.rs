//! Directory readmission retires gesture forks left unsettled by the previous process.
use worth_query_declaration::facade::application_schema::ApplicationSchema;
use worth_query_execution::facade::{
    application_contribution::{WorthQueryAdvancementDenial, WorthQueryBootstrapAdvancementPhase},
    primary_graph::{
        WorthQueryApplicationProductBranchCloseDenial, WorthQueryPrimaryGraphApplicationRuntime,
    },
    product::WorthQueryProductBranchInventoryDenial,
};

#[derive(Debug)]
pub enum GestureRecoveryDenial {
    Inventory(WorthQueryProductBranchInventoryDenial),
    Advancement(WorthQueryAdvancementDenial),
    Close(WorthQueryApplicationProductBranchCloseDenial),
}

worth_query_admission::query_denial_report!(
    GestureRecoveryDenial, "query.host.home.gesture_recovery", "An abandoned workspace gesture could not be retired.",
    match {
        Self::Inventory(_) => (Unavailable),
        Self::Advancement(cause) => (from cause),
        Self::Close(_) => (Unavailable),
    }
);

/// An opening with none to retire advances nothing.
pub(super) fn retire_unsettled_gestures<Schema: ApplicationSchema>(
    bootstrap: &WorthQueryBootstrapAdvancementPhase<'_>,
    graph: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
) -> Result<(), GestureRecoveryDenial> {
    let serving = graph.current_world();
    let mut gestures = graph
        .branches()
        .recoverable_workspace_gestures(&bootstrap.execution_request())
        .map_err(GestureRecoveryDenial::Inventory)?;
    gestures.retain(|branch| *branch != serving);
    if gestures.is_empty() {
        return Ok(());
    }
    graph
        .with_bootstrap_handed_off_advancement(bootstrap, true, |phase| {
            for branch in gestures {
                graph
                    .on_branch(branch)
                    .close(&phase)
                    .map_err(GestureRecoveryDenial::Close)?;
            }
            Ok(())
        })
        .map_err(GestureRecoveryDenial::Advancement)?
}
