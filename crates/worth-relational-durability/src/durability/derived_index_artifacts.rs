use worth_relational_branch::internal_port as branch;
use worth_relational_contracts::internal_port as contracts;
pub mod captured_decode;
pub mod checkpoint_delta;
pub mod decode_budget;
pub mod frozen_checkpoint;
pub mod funding;
pub use frozen_checkpoint::FrozenIndexCheckpoint;
pub mod basis_root_readmission;
pub mod cold_checkpoint;
pub mod generation_decode_quote;
pub(crate) mod managed_position;
pub mod original_capture;

pub(crate) use checkpoint_delta::CompleteIndexCheckpointView;
pub use checkpoint_delta::DerivedIndexCheckpointArtifacts;

use branch::history::data::canonical_commit_envelope::CanonicalCommitEnvelope;
use branch::indexes::data::DerivedIndexArtifacts;
use worth_relational_indexes::internal_port::runtime::state::subsystems::indexing::checkpoint_image::admission::{
    require_checkpoint_generation_frontier, require_generation_affinity,
    require_unique_checkpoint_generation, validate_checkpoint_generation,
};
use worth_relational_indexes::internal_port::runtime::state::subsystems::indexing::IndexingSubsystem;

pub fn restore_checkpoint_index_generations(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    lane: &contracts::storage::substrate::maintenance::reconstruction::ReconstructionLane<'_>,
    indexes: &mut worth_relational_indexes::internal_port::runtime::state::subsystems::indexing::IndexingState,
    history: &branch::runtime::state::subsystems::history::HistorySubsystem,
    legacy: &DerivedIndexArtifacts,
    checkpoint: Option<&DerivedIndexCheckpointArtifacts>,
    generation_frontier: u64,
) -> Result<usize, contracts::durability::data::recovery_stop::RelationalRecoveryStop> {
    require_checkpoint_generation_frontier(generation_frontier)?;
    let generations = if let Some(checkpoint) = checkpoint {
        if !legacy.is_empty() {
            return Err(corrupt("checkpoint mixes legacy and delta index artifacts").into());
        }
        checkpoint.readmit(lane)?
    } else {
        legacy.generations().to_vec()
    };
    let mut seen = worth_execution::ExecutionOrderedMap::default();
    for generation in &generations {
        execution.consult().map_err(|cause| {
            contracts::durability::data::recovery_stop::RelationalRecoveryStop::Request(
                cause.into(),
            )
        })?;
        require_unique_checkpoint_generation(seen.get(&generation.generation_id).is_some())?;
        validate_checkpoint_generation(
            execution,
            lane,
            generation,
            indexes.definition(generation.index_id).map(AsRef::as_ref),
            history,
            generation_frontier,
        )?;
        seen.insert_cloned_native_for_request(&generation.generation_id, &(), *execution)
            .map_err(contracts::durability::data::recovery_stop::map_stop)?;
    }
    let readmitted = generations.len();
    for generation in generations {
        indexes.restore_generation(generation);
    }
    Ok(readmitted)
}

fn corrupt(detail: &str) -> contracts::durability::data::recovery_errors::DurabilityError {
    contracts::durability::data::recovery_errors::DurabilityError::new(
        contracts::durability::data::recovery_errors::RecoveryFailureClass::CorruptCheckpoint,
        detail,
    )
}

pub struct AdmittedEnvelopeIndexArtifacts<'a>(&'a DerivedIndexArtifacts);

pub fn admit_envelope_derived_index_artifacts(
    envelope: &CanonicalCommitEnvelope,
) -> Result<
    AdmittedEnvelopeIndexArtifacts<'_>,
    contracts::durability::data::recovery_errors::DurabilityError,
> {
    for generation in envelope.derived_index_artifacts().generations() {
        require_generation_affinity(generation)?;
    }
    Ok(AdmittedEnvelopeIndexArtifacts(
        envelope.derived_index_artifacts(),
    ))
}

impl AdmittedEnvelopeIndexArtifacts<'_> {
    pub fn install<'a, Owner>(self, owner: &'a Owner)
    where
        &'a Owner: Into<&'a IndexingSubsystem>,
    {
        let indexes = owner.into();
        for generation in self.0.generations() {
            indexes.restore_generation(generation.clone());
        }
    }
}
