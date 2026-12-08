use super::denied;
use crate::filesystem_media::artifact_tree::append_handle::CachedArtifactAppend;
use crate::filesystem_media::artifact_tree::publication_effect::{
    ArtifactTreePublicationEffect, ArtifactTreePublicationEffectOutcome,
    ScheduledArtifactTreePublicationEffectOutcome,
};
use crate::filesystem_media::artifact_tree::{
    ArtifactTreeFailure, ArtifactTreeFailureKind, ArtifactTreeFile, ArtifactTreeMedia,
};
use crate::filesystem_media::artifact_tree_effects::begin_identified;
use crate::filesystem_media::FilesystemMediaOwner;
use crate::{
    filesystem_media::{MediaOperationRole, SyncStrength},
    BackendQueueExecutionAdaptation, BackendQueueExecutionPlanBinding,
};

impl ArtifactTreeMedia<'_> {
    /// Flushes one artifact at the named strength. Only the WAL group barrier
    /// passes anything but `Full`; root publication, checkpoint and recovery
    /// flushes are always `Full`.
    pub fn synchronize_scheduled_file(
        &self,
        artifact: &ArtifactTreeFile,
        strength: SyncStrength,
        binding: BackendQueueExecutionPlanBinding,
        adaptation: BackendQueueExecutionAdaptation,
    ) -> ScheduledArtifactTreePublicationEffectOutcome {
        self.schedule_effect(binding, adaptation, |media| {
            media.synchronize_file_observed(artifact, strength)
        })
    }

    pub fn synchronize_file_effect(
        &self,
        artifact: &ArtifactTreeFile,
    ) -> ArtifactTreePublicationEffectOutcome {
        self.synchronize_file_observed(artifact, SyncStrength::Full)
    }

    pub(in crate::filesystem_media::artifact_tree) fn synchronize_file_observed(
        &self,
        artifact: &ArtifactTreeFile,
        strength: SyncStrength,
    ) -> ArtifactTreePublicationEffectOutcome {
        let owner = match self.operation_owner() {
            Ok(owner) => owner,
            Err(failure) => {
                return ArtifactTreePublicationEffectOutcome::DeniedBeforeEffect(failure)
            }
        };
        let key = artifact.coordination_key();
        let _coordination = match owner.begin_artifact_append_mutation(key.clone()) {
            Ok(coordination) => coordination,
            Err(_) => return denied(),
        };
        let cache = owner.artifact_handles();
        let (lease, cached) = cache.map_or((None, None), |cache| {
            let (lease, cached) = cache.take_append(&key);
            (Some(lease), cached)
        });
        // Only appends cache a handle: a miss opens one for this
        // synchronization alone and leaves the cached handle in place.
        let (open, hit) = match cached {
            Some(cached) => (cached, true),
            None => match self.open_appendable(&owner, artifact, key) {
                Ok(open) => (open, false),
                Err(failure) => {
                    return ArtifactTreePublicationEffectOutcome::DeniedBeforeEffect(failure);
                }
            },
        };
        let outcome = self.synchronize_open(&owner, &open, artifact, strength);
        if let (true, Some(cache), Some(lease)) = (hit, cache, lease)
            && matches!(outcome, ArtifactTreePublicationEffectOutcome::Completed(_))
        {
            cache.restore_append(lease, open);
        }
        outcome
    }

    fn synchronize_open(
        &self,
        owner: &FilesystemMediaOwner,
        open: &CachedArtifactAppend,
        artifact: &ArtifactTreeFile,
        strength: SyncStrength,
    ) -> ArtifactTreePublicationEffectOutcome {
        let effect = ArtifactTreePublicationEffect::FileSynchronization(artifact.clone());
        let CachedArtifactAppend { file, sequence, .. } = open;
        let _sequence = sequence.lock();
        let Some((operation, attempt)) =
            begin_identified(owner, MediaOperationRole::SynchronizeFileState, 0)
        else {
            return denied();
        };
        if let Some(error) = attempt
            .fail_before_error()
            .or_else(|| attempt.barrier_error())
        {
            attempt.denied();
            return ArtifactTreePublicationEffectOutcome::DeniedBeforeEffect(
                ArtifactTreeFailure::io(ArtifactTreeFailureKind::DeniedBeforeEffect, &error),
            );
        }
        match crate::filesystem_media::os_synchronization::synchronize_state(file, strength) {
            Ok(()) if attempt.effect_observation_is_indeterminate() => {
                attempt.indeterminate(0);
                self.indeterminate(owner, effect, operation, None)
            }
            Ok(()) => {
                owner.boundary().counters().file_sync(strength);
                attempt.completed(0);
                self.completed(owner, effect, operation)
            }
            Err(error) => {
                attempt.indeterminate(0);
                self.indeterminate(owner, effect, operation, Some(&error))
            }
        }
    }
}
