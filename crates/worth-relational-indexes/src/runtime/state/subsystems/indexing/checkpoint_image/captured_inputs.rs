//! Validate the authenticated checkpoint roster without publishing a generation.
use super::{admission::validate_checkpoint_generation, CapturedCheckpointGenerations};
use crate::branch::indexes::data::DerivedIndexGeneration;
use crate::contracts::durability::data::recovery_errors::{
    DurabilityError, DurabilityErrorOwnerPort as _,
};
use crate::contracts::durability::data::recovery_stop::RelationalRecoveryStop;
use crate::contracts::history::data::coordinates::BranchId;
use crate::contracts::indexes::data::definition::DerivedIndexGenerationId;
use crate::contracts::storage::substrate::maintenance::reconstruction::ReconstructionLane;
use crate::indexes::authority::checkpoint_admission::validate_checkpoint_binding_lineage;
use worth_execution::{ExecutionOrderedMap, ExecutionRequest};
use worth_relational_branch::internal_port::indexes::retained_definition::RetainedDerivedIndexDefinition;
use worth_relational_branch::internal_port::runtime::state::subsystems::history::HistorySubsystem;

pub fn validate(
    lane: &ReconstructionLane<'_>,
    history: &HistorySubsystem,
    definitions: &[RetainedDerivedIndexDefinition],
    frontier: u64,
    captured: &CapturedCheckpointGenerations,
    retired_fork_parent: &dyn Fn(&BranchId) -> Option<BranchId>,
    request: &ExecutionRequest<'_, '_>,
) -> Result<(), RelationalRecoveryStop> {
    let mut seen = worth_execution::ExecutionOrderedMap::default();
    for generation in captured.generations.iter().map(AsRef::as_ref) {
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
        let branch_scoped = definition.is_some_and(|definition| definition.branch_scoped);
        seen.insert_cloned_native_for_request(
            &generation.generation_id,
            &(generation, branch_scoped),
            *request,
        )
        .map_err(crate::contracts::durability::data::recovery_stop::map_stop)?;
    }
    validate_carried_bases(
        history,
        definitions,
        captured,
        &seen,
        retired_fork_parent,
        request,
    )
}

/// Carried selections preserve admitted affinity and writer ordering.
fn validate_carried_bases(
    history: &HistorySubsystem,
    definitions: &[RetainedDerivedIndexDefinition],
    captured: &CapturedCheckpointGenerations,
    seen: &ExecutionOrderedMap<DerivedIndexGenerationId, (&DerivedIndexGeneration, bool)>,
    retired_fork_parent: &dyn Fn(&BranchId) -> Option<BranchId>,
    request: &ExecutionRequest<'_, '_>,
) -> Result<(), RelationalRecoveryStop> {
    let mut prior = None;
    for basis in &captured.bases {
        consult(request)?;
        let key = (&basis.branch, basis.version);
        if prior.is_some_and(|prior| prior >= key) {
            return Err(
                DurabilityError::corrupt_checkpoint("unordered original index basis").into(),
            );
        }
        prior = Some(key);
        history.validate_recovered_scoped_index_basis(
            request,
            &basis.branch,
            basis.commit,
            basis.version,
            basis.schema,
        )?;
        let mut bound = None;
        for (index, generation) in &basis.bindings {
            consult(request)?;
            let (generation, branch_scoped) = seen.get(generation).ok_or_else(|| {
                DurabilityError::corrupt_checkpoint(
                    "original index basis generation is unavailable",
                )
            })?;
            if generation.index_id != *index
                || generation.applicability.schema_version != basis.schema
                || generation.applicability.version_id > basis.version
                || bound.is_some_and(|bound| bound >= *index)
            {
                return Err(DurabilityError::corrupt_checkpoint(
                    "original index basis binding has inconsistent affinity",
                )
                .into());
            }
            validate_checkpoint_binding_lineage(
                request,
                history,
                &basis.branch,
                *branch_scoped,
                generation,
                retired_fork_parent,
            )?;
            bound = Some(*index);
        }
        let mut empty = None;
        for index in &basis.empty {
            consult(request)?;
            let defined = definitions
                .iter()
                .any(|definition| definition.index_id == *index);
            if !defined
                || empty.is_some_and(|empty| empty >= *index)
                || basis
                    .bindings
                    .binary_search_by_key(index, |(bound, _)| *bound)
                    .is_ok()
            {
                return Err(DurabilityError::corrupt_checkpoint(
                    "original index empty selection is inconsistent",
                )
                .into());
            }
            empty = Some(*index);
        }
    }
    Ok(())
}

fn consult(request: &ExecutionRequest<'_, '_>) -> Result<(), RelationalRecoveryStop> {
    request
        .consult()
        .map_err(|cause| RelationalRecoveryStop::Request(cause.into()))
}
