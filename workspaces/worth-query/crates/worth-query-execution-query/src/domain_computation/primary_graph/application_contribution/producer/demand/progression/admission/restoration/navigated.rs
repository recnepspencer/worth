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
    recovered_at_selected_head: bool,
) -> Result<Option<WorthQueryReadmittedAcceptedOutput>, WorthQueryOutputDemandDenial> {
    let Some(occurrence) = source.selected_product_occurrence() else {
        return Ok(None);
    };
    let observation = world
        .observe_product_branch_occurrence(occurrence)
        .map_err(|_| missing_verified_root())?;
    if (!recovered_at_selected_head && !observation.is_workspace_navigation())
        || source.selected_product_commit() != Some(observation.selected_commit())
    {
        return Ok(None);
    }
    let Some(mut output) = lineage
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .checkpoint_output(settlement)?
    else {
        return Ok(None);
    };
    output.observation = Some(observation);
    Ok(Some(output))
}
