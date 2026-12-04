//! Enrich a binding refusal from the selected Native checkpoint before descriptor publication.
use super::{prepare_original, validate_selected_checkpoint, Denial, SelectedHomeSource};
use crate::descriptor::ApplicationHomeDescriptorDenial;
use std::sync::Arc;
use worth_execution::ExecutionRequest;
use worth_foundational::facade::HomeIdentity;
use worth_query_installation::facade::WorthQueryInstalledApplicationSchemaContractCatalog;
use worth_relational::facade::durability::RelationalRecoveryStop;
use worth_store::physical_runtime::ServingPhysicalRuntime;

pub(in crate::open) fn describe_checkpoint_refusal(
    refusal: &mut Denial,
    serving: &Arc<ServingPhysicalRuntime>,
    source: &SelectedHomeSource,
    target: &WorthQueryInstalledApplicationSchemaContractCatalog,
    request: &ExecutionRequest<'_, '_>,
) -> Result<(), Denial> {
    let Denial::Descriptor(ApplicationHomeDescriptorDenial::TransitionRequired {
        recorded,
        requested,
        native_recovery_cause,
        ..
    }) = refusal
    else {
        return Ok(());
    };
    if recorded.schema() == requested.schema() {
        return Ok(());
    }
    let required: Vec<_> = target.record_formats().collect();
    if required.is_empty() {
        return Ok(());
    }
    let Some(selected) = source
        .selected(serving, request)
        .map_err(Denial::Checkpoint)?
    else {
        return Ok(());
    };
    let home = HomeIdentity::from_observed_bytes(serving.store_identity().bytes())
        .map_err(|_| Denial::Descriptor(ApplicationHomeDescriptorDenial::IdentityMismatch))?;
    let preparation = prepare_original(serving, Some(&selected), request)?;
    validate_selected_checkpoint(&preparation, &selected, home, request)?;
    if let Some(error) = preparation
        .inspect_required_record_format(&required, request)
        .map_err(Denial::Relational)?
    {
        *native_recovery_cause = Some(Box::new(RelationalRecoveryStop::Durability(error)));
    }
    Ok(())
}
