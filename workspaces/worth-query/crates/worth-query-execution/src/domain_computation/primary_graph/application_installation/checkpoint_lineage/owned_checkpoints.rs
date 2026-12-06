//! Activate owned descriptors at the live Product images selected by World.
use super::*;
use worth_runtime_world::facade::ProductBranchInventoryDenial;

pub(super) fn readmit_at_heads<Schema: ApplicationSchema>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    execution: &worth_execution::ExecutionRequest<'_, '_>,
) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
    let graph = application.inner.primary_provider.graph_ref();
    let mut lineage = graph
        .output_lineage_ref()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let routes: Vec<_> = lineage.recovered_owned_routes().cloned().collect();
    if routes.is_empty() {
        return Ok(());
    }
    let world = application
        .inner
        .product_runtime
        .owner_ref()
        .observation_port();
    let branches = world
        .installed_product_branches(execution)
        .map_err(|stop| {
            use worth_runtime_world::facade::RuntimeWorldServiceDenial;
            match stop {
                RuntimeWorldServiceDenial::Denied(ProductBranchInventoryDenial::Request(cause)) => {
                    super::super::super::application_checkpoint::CheckpointDecodeDenial::execution(
                        cause,
                    )
                    .into_installation_denial()
                }
                _ => unavailable("owned checkpoint branch inventory"),
            }
        })?;
    for branch in branches.branches() {
        if branch.unsettled_workspace_gesture_parent().is_some() {
            continue;
        }
        let observation = world
            .observe_product_branch_occurrence(branch.lifecycle_incarnation())
            .map_err(|_| unavailable("owned checkpoint branch observation"))?;
        for (family, scope, partition) in &routes {
            let selection = lineage
                .select_output_publication(
                    execution,
                    graph
                        .application_publication_ref()
                        .map(std::sync::Arc::as_ref),
                    graph.layout_ref(),
                    observation.basis().relational_basis(),
                    family,
                    *scope,
                    partition,
                )
                .map_err(denial)?;
            lineage
                .readmit_selected_owned_output(
                    execution,
                    application.inner.execution().authority_identity().as_u64(),
                    &application.inner.installed_schema.binding_identity(),
                    &observation,
                    &selection,
                )
                .map_err(denial)?;
        }
    }
    Ok(())
}

pub(super) fn denial(
    stop: worth_relational::facade::mvcc::CompanionPreflightStop,
) -> WorthQueryPrimaryGraphInstallationDenial {
    use super::super::super::application_checkpoint::{
        facts::FactDecodeDenial, CheckpointDecodeDenial,
    };
    use worth_relational::facade::mvcc::CompanionPreflightStop as Stop;
    match stop {
        Stop::Execution(cause) => {
            CheckpointDecodeDenial::from_fact(FactDecodeDenial::Execution(cause))
                .into_installation_denial()
        }
        _ => unavailable("owned output checkpoint selection"),
    }
}

fn unavailable(message: &str) -> WorthQueryPrimaryGraphInstallationDenial {
    super::super::super::application_checkpoint::CheckpointDecodeDenial::from(message.to_owned())
        .into_installation_denial()
}
