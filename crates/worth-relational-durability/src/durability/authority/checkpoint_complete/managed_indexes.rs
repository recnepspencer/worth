//! Seal managed Source material through the Complete derived-index member.
use crate::durability::derived_index_artifacts::managed_position::position;
use worth_execution::ExecutionRequest;
use worth_relational_branch::internal_port::validation::candidate_source::image::checkpoint::ManagedIndexCheckpointArtifact;
use worth_relational_contracts::internal_port::durability::data::native_checkpoint_capture_denial::RelationalNativeCheckpointCaptureDenial as Denial;
use worth_relational_contracts::internal_port::durability::data::recovery_errors::{
    DurabilityError, RecoveryFailureClass,
};

pub(super) fn capture(
    components: &super::super::checkpoint_components::CapturedCompleteComponents,
    execution: &ExecutionRequest<'_, '_>,
) -> Result<Vec<ManagedIndexCheckpointArtifact>, Denial> {
    let mut artifacts = Vec::new();
    for (basis, root) in components.observations() {
        let Some(image) = root.managed_source_image.for_branch(basis.branch_id()) else {
            continue;
        };
        let image = image
            .selected_source_image()
            .map_err(|cause| failure(format!("{cause:?}")))?;
        let Some(position) = position(basis, root.schema_authority().schema_version())
            .map_err(|cause| failure(cause.to_string()))?
        else {
            continue;
        };
        image
            .append_checkpoint_artifacts(execution, &position, &mut artifacts)
            .map_err(failure)?;
    }
    Ok(artifacts)
}

fn failure(detail: String) -> Denial {
    DurabilityError::new(RecoveryFailureClass::CorruptCheckpoint, detail).into()
}

/// A cold checkpoint can advance without demanding an unopened posting member.
pub(super) fn carry_if_unopened(
    metadata: &mut super::metadata::CheckpointMetadataMembers,
    prior: Option<&crate::durability::data::RelationalCheckpointManifest>,
    placement: &crate::durability::data::RelationalCheckpointArtifactPolicy<'_>,
    execution: &ExecutionRequest<'_, '_>,
) -> Result<(), Denial> {
    use crate::durability::data::{RelationalCheckpointArtifactPolicy, RelationalCheckpointMember};

    if metadata.managed_indexes.is_some() {
        return Ok(());
    }
    let RelationalCheckpointArtifactPolicy::ExternalMembers {
        current_members, ..
    } = placement;
    let Some(locator) = prior
        .and_then(|manifest| manifest.managed_indexes)
        .filter(|locator| current_members.contains(locator))
    else {
        return Ok(());
    };
    metadata
        .members
        .insert_cloned_native_for_request(
            &locator,
            &RelationalCheckpointMember::Carried { locator },
            *execution,
        )
        .map_err(super::metadata::map_stop)?;
    metadata.managed_indexes = Some(locator);
    Ok(())
}
