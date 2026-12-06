//! Read a performed checkpoint at the exact workspace head selected by demand.

use std::sync::{Mutex, PoisonError};

use crate::domain_computation::primary_graph::{
    application_output_demand::WorthQueryReadmittedAcceptedOutput,
    output_lineage::{RecordedSettlementIdentity, WorthQueryApplicationOutputLineage},
};
use worth_runtime_world::facade::RuntimeWorldObservationPort;

use super::{missing_verified_root, WorthQueryObservedSource, WorthQueryOutputDemandDenial};

pub(super) fn capture<Query>(
    world: &RuntimeWorldObservationPort,
    lineage: &Mutex<WorthQueryApplicationOutputLineage>,
    source: &WorthQueryObservedSource<Query>,
    settlement: &RecordedSettlementIdentity,
) -> Result<Option<WorthQueryReadmittedAcceptedOutput>, WorthQueryOutputDemandDenial> {
    let Some(occurrence) = source.selected_product_occurrence() else {
        return Ok(None);
    };
    let observation = world
        .observe_product_branch_occurrence(occurrence)
        .map_err(|_| missing_verified_root())?;
    if source.selected_product_commit() != Some(observation.selected_commit()) {
        return Ok(None);
    }
    let Some(mut output) = lineage
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .capture_checkpoint_output(settlement, !observation.is_workspace_navigation())?
    else {
        return Ok(None);
    };
    output.observation = Some(observation);
    Ok(Some(output))
}

/// Recheck custody at the same Native image used to compare the checkpoint facts.
pub(super) fn matches_current(
    graph: &worth_query_execution_lineage::facade::primary_graph::WorthQueryPrimaryGraphIntegrationHandle,
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    observation: &worth_runtime_world::facade::ProductBranchObservation,
    output: &WorthQueryReadmittedAcceptedOutput,
) -> Result<bool, WorthQueryOutputDemandDenial> {
    use worth_query_execution_lineage::facade::ports::PrimaryGraphIntegrationHandleInternalPort as _;
    let lineage = graph
        .output_lineage_ref()
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    let Some((family, _)) = lineage
        .checkpoint_family_role(output.correspondence.binding_type())
        .map_err(|_| missing_verified_root())?
    else {
        return Ok(false);
    };
    let checkpoint = &output.checkpoint;
    lineage
        .select_output_publication(
            execution,
            graph
                .application_publication_ref()
                .map(std::sync::Arc::as_ref),
            graph.layout_ref(),
            observation.basis().relational_basis(),
            family,
            checkpoint.scope,
            &checkpoint.source_partition,
        )
        .and_then(|selection| selection.admits_checkpoint(execution, checkpoint))
        .map_err(super::restoration_resource_denial)
}
