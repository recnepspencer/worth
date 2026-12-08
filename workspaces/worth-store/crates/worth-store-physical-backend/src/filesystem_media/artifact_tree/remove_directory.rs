//! Remove one empty confined artifact directory and synchronize its parent.
use super::super::artifact_tree_effects::{begin, synchronize_directory};
use super::{
    ArtifactTreeDirectory, ArtifactTreeFailure, ArtifactTreeFailureKind, ArtifactTreeMedia,
};
use crate::filesystem_media::MediaOperationRole;

impl ArtifactTreeMedia<'_> {
    pub fn remove_empty_directory_durably(
        &self,
        directory: &ArtifactTreeDirectory,
    ) -> Result<(), ArtifactTreeFailure> {
        let owner = self.operation_owner()?;
        let (name, parent) = directory
            .components
            .split_last()
            .ok_or_else(|| ArtifactTreeFailure::structural(ArtifactTreeFailureKind::Damaged))?;
        let _coordination = owner
            .begin_artifact_namespace_mutation(vec![directory.coordination_key()])
            .map_err(|_| {
                ArtifactTreeFailure::structural(ArtifactTreeFailureKind::DeniedBeforeEffect)
            })?;
        let parent = self.open_components(&owner, directory.root, parent)?;
        let attempt = begin(&owner, MediaOperationRole::Delete, 0);
        if let Some(error) = attempt.fail_before_error() {
            attempt.denied();
            return Err(ArtifactTreeFailure::io(
                ArtifactTreeFailureKind::DeniedBeforeEffect,
                &error,
            ));
        }
        match parent.remove_dir(name) {
            Ok(()) if attempt.effect_observation_is_indeterminate() => {
                attempt.indeterminate(0);
                Err(ArtifactTreeFailure::structural(
                    ArtifactTreeFailureKind::IndeterminateEffect,
                ))
            }
            Ok(()) => {
                owner.boundary().counters().deletion();
                attempt.completed(0);
                synchronize_directory(&owner, &parent)
            }
            Err(error) => {
                attempt.denied();
                Err(ArtifactTreeFailure::io(
                    ArtifactTreeFailureKind::DeniedBeforeEffect,
                    &error,
                ))
            }
        }
    }
}
