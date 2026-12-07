//! Directory readmission retires abandoned operation branches.
mod review_branches;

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
    ReviewInventory(
        worth_runtime_world::facade::RuntimeWorldServiceDenial<
            worth_runtime_world::facade::ProductBranchInventoryDenial,
        >,
    ),
    ReviewCustody(worth_store_application::HomeBranchCustodyDenial),
    Advancement(WorthQueryAdvancementDenial),
    Close(WorthQueryApplicationProductBranchCloseDenial),
}

worth_query_admission::query_denial_report!(
    GestureRecoveryDenial, "query.host.home.gesture_recovery", "An abandoned operation branch could not be retired.",
    match {
        Self::Inventory(_) | Self::ReviewInventory(_) => (Unavailable),
        Self::ReviewCustody(cause) => (from cause),
        Self::Advancement(cause) => (from cause),
        Self::Close(_) => (Unavailable),
    }
);

/// An opening with none to retire advances nothing.
pub(super) fn retire_abandoned_branches<Schema: ApplicationSchema>(
    bootstrap: &WorthQueryBootstrapAdvancementPhase<'_>,
    graph: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    custody: &worth_store_application::HomeBranchCustody,
) -> Result<(), GestureRecoveryDenial> {
    let serving = graph.current_world();
    let mut abandoned = graph
        .branches()
        .recoverable_workspace_gestures(&bootstrap.execution_request())
        .map_err(GestureRecoveryDenial::Inventory)?;
    abandoned.extend(review_branches::abandoned(bootstrap, graph, custody)?);
    abandoned.retain(|branch| *branch != serving);
    if abandoned.is_empty() {
        return Ok(());
    }
    graph
        .with_bootstrap_handed_off_advancement(bootstrap, true, |phase| {
            for branch in abandoned {
                graph
                    .on_branch(branch)
                    .close(&phase)
                    .map_err(GestureRecoveryDenial::Close)?;
            }
            Ok(())
        })
        .map_err(GestureRecoveryDenial::Advancement)?
}
