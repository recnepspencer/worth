//! Seal managed Source material through the Complete derived-index member.
use crate::durability::data::{
    RelationalCheckpointArtifactPolicy, RelationalCheckpointDirectory,
    RelationalCheckpointManifest, RelationalCheckpointMember,
};
use crate::durability::derived_index_artifacts::{
    cold_checkpoint::read_managed_member, managed_position::position,
};
use std::collections::{BTreeMap, BTreeSet};
use super::super::checkpoint_components::CapturedCompleteComponents;
use worth_execution::ExecutionRequest;
use worth_relational_branch::internal_port::validation::candidate_source::image::checkpoint::ManagedIndexCheckpointArtifact;
use worth_relational_contracts::internal_port::durability::data::native_checkpoint_capture_denial::{
    capture_stop, RelationalNativeCheckpointCaptureDenial as Denial,
};
use worth_relational_contracts::internal_port::durability::data::recovery_stop::RelationalRecoveryStop;
use worth_relational_storage::internal_port::durability::medium::cold_source::RelationalDurableMemberLocator;
use worth_relational_contracts::internal_port::durability::data::recovery_errors::{
    DurabilityError, RecoveryFailureClass,
};

pub(super) fn capture(
    components: &CapturedCompleteComponents,
    prior: Option<&RelationalCheckpointDirectory>,
    placement: &RelationalCheckpointArtifactPolicy<'_>,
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
    // With no newly captured roots the selected member can be carried without I/O.
    if !artifacts.is_empty()
        && let Some(directory) = prior
        && let Some(member) = selected_member(&directory.manifest, placement)
    {
        match read_managed_member(directory, member, execution) {
            Ok(prior) => retain_unopened(components, &mut artifacts, prior)?,
            Err(RelationalRecoveryStop::Durability(error))
                if error.storage_unavailable.is_some() => {}
            Err(stop) => return Err(capture_stop(stop)),
        }
    }
    Ok(artifacts)
}

fn retain_unopened(
    components: &CapturedCompleteComponents,
    artifacts: &mut Vec<ManagedIndexCheckpointArtifact>,
    prior: Vec<ManagedIndexCheckpointArtifact>,
) -> Result<(), Denial> {
    let mut exact = BTreeMap::new();
    for (basis, root) in components.observations() {
        if let Some(position) = position(basis, root.schema_authority().schema_version())
            .map_err(|cause| failure(cause.to_string()))?
        {
            exact.insert(position.branch_lineage, position);
        }
    }
    let key = |artifact: &ManagedIndexCheckpointArtifact| {
        (
            artifact.program,
            artifact.scope,
            artifact.position.branch_lineage,
        )
    };
    let mut covered = artifacts.iter().map(key).collect::<BTreeSet<_>>();
    artifacts.extend(prior.into_iter().filter(|artifact| {
        exact.get(&artifact.position.branch_lineage) == Some(&artifact.position)
            && covered.insert(key(artifact))
    }));
    Ok(())
}

fn selected_member(
    prior: &RelationalCheckpointManifest,
    placement: &RelationalCheckpointArtifactPolicy<'_>,
) -> Option<RelationalDurableMemberLocator> {
    let RelationalCheckpointArtifactPolicy::ExternalMembers {
        current_members, ..
    } = placement;
    prior
        .managed_indexes
        .filter(|locator| current_members.contains(locator))
}

fn failure(detail: String) -> Denial {
    DurabilityError::new(RecoveryFailureClass::CorruptCheckpoint, detail).into()
}

/// A cold checkpoint can advance without demanding an unopened posting member.
pub(super) fn carry_if_unopened(
    metadata: &mut super::metadata::CheckpointMetadataMembers,
    prior: Option<&RelationalCheckpointManifest>,
    placement: &RelationalCheckpointArtifactPolicy<'_>,
    execution: &ExecutionRequest<'_, '_>,
) -> Result<(), Denial> {
    if metadata.managed_indexes.is_some() {
        return Ok(());
    }
    let Some(locator) = prior.and_then(|manifest| selected_member(manifest, placement)) else {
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
