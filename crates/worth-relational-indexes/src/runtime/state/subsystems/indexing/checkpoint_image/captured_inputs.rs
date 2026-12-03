//! Validate the authenticated checkpoint roster without publishing a generation.
use super::{admission::validate_checkpoint_generation, CapturedCheckpointGenerations};
use crate::contracts::durability::data::recovery_errors::{
    DurabilityError, DurabilityErrorOwnerPort as _,
};
use crate::contracts::durability::data::recovery_stop::RelationalRecoveryStop;
use crate::contracts::storage::substrate::maintenance::reconstruction::ReconstructionLane;
use crate::indexes::authority::checkpoint_admission::{
    admit_checkpoint_index_basis, require_checkpoint_index_basis_order, CheckpointIndexCatalog,
};
use worth_execution::ExecutionRequest;
use worth_relational_branch::internal_port::indexes::retained_definition::RetainedDerivedIndexDefinition;
use worth_relational_branch::internal_port::runtime::state::subsystems::history::HistorySubsystem;

pub fn validate(
    lane: &ReconstructionLane<'_>,
    history: &HistorySubsystem,
    definitions: &[RetainedDerivedIndexDefinition],
    frontier: u64,
    captured: &CapturedCheckpointGenerations,
    request: &ExecutionRequest<'_, '_>,
) -> Result<(), RelationalRecoveryStop> {
    let mut seen = worth_execution::ExecutionOrderedMap::default();
    for generation in captured.generations.iter() {
        consult(request)?;
        if seen.get(&generation.generation_id).is_some() {
            return Err(
                DurabilityError::corrupt_checkpoint("duplicate original index generation").into(),
            );
        }
        let definition = definitions
            .iter()
            .find(|definition| definition.index_id == generation.index_id);
        validate_checkpoint_generation(
            request,
            lane,
            generation,
            definition.map(AsRef::as_ref),
            history,
            frontier,
        )?;
        seen.insert_cloned_native_for_request(&generation.generation_id, &generation, *request)
            .map_err(crate::contracts::durability::data::recovery_stop::map_stop)?;
    }
    require_checkpoint_index_basis_order(request, &captured.bases)?;
    for basis in &captured.bases {
        admit_checkpoint_index_basis(
            request,
            history,
            CheckpointIndexCatalog::Captured {
                definitions,
                generations: &seen,
            },
            basis,
            None,
        )?;
    }
    Ok(())
}

fn consult(request: &ExecutionRequest<'_, '_>) -> Result<(), RelationalRecoveryStop> {
    request
        .consult()
        .map_err(|cause| RelationalRecoveryStop::Request(cause.into()))
}
