use crate::filesystem_media::FilesystemMediaOwner;
use std::io::{Seek, SeekFrom};

use super::append_handle::CachedArtifactAppend;
use super::artifact_write_payload::ArtifactWritePayload;
use super::{
    ArtifactAppendOutcome, ArtifactAppendRange, ArtifactTreeFailure, ArtifactTreeFailureKind,
    ArtifactTreeFile, ArtifactTreeMedia, CompletedArtifactAppend, CompletedScheduledArtifactAppend,
    IndeterminateArtifactAppend, ScheduledArtifactAppendOutcome,
};
use crate::{BackendQueueExecutionAdaptation, BackendQueueExecutionPlanBinding};

impl ArtifactTreeMedia<'_> {
    /// Appends exact bytes at the current EOF under one admitted scheduler plan.
    ///
    /// This operation performs no durability barrier. Completion proves only
    /// that the complete requested bytes were observed written.
    pub fn append_scheduled_artifact_exact_at(
        &self,
        artifact: &ArtifactTreeFile,
        range: ArtifactAppendRange,
        bytes: &[u8],
        binding: BackendQueueExecutionPlanBinding,
        adaptation: BackendQueueExecutionAdaptation,
    ) -> ScheduledArtifactAppendOutcome {
        self.append_scheduled_payload_at(
            artifact,
            range,
            ArtifactWritePayload::raw(bytes),
            binding,
            adaptation,
        )
    }

    pub(super) fn append_scheduled_payload_at(
        &self,
        artifact: &ArtifactTreeFile,
        range: ArtifactAppendRange,
        payload: ArtifactWritePayload<'_>,
        binding: BackendQueueExecutionPlanBinding,
        adaptation: BackendQueueExecutionAdaptation,
    ) -> ScheduledArtifactAppendOutcome {
        let ticket = match crate::BackendQueueExecutionAuthority::store_owned().issue_ticket(
            binding,
            self.execution_capability,
            adaptation,
        ) {
            Ok(ticket) => ticket,
            Err(_) => {
                return ScheduledArtifactAppendOutcome::DeniedBeforeEffect(
                    ArtifactTreeFailure::structural(ArtifactTreeFailureKind::DeniedBeforeEffect),
                );
            }
        };
        match self.append_payload_exact_at(artifact, range, payload) {
            ArtifactAppendOutcome::Completed(physical) => {
                ScheduledArtifactAppendOutcome::Completed(Box::new(
                    CompletedScheduledArtifactAppend {
                        physical,
                        queue: ticket.begin_completion().observe_queue_depth(1).complete(),
                    },
                ))
            }
            ArtifactAppendOutcome::DeniedBeforeEffect(failure) => {
                ScheduledArtifactAppendOutcome::DeniedBeforeEffect(failure)
            }
            ArtifactAppendOutcome::Indeterminate(failure) => {
                ScheduledArtifactAppendOutcome::Indeterminate(failure)
            }
        }
    }

    /// Appends exact bytes at `range.offset()`, which must be the file length.
    ///
    /// A completed append keeps the file open for the next append to the same
    /// artifact (see `append_handle`); a denied or indeterminate one closes it.
    pub fn append_artifact_exact_at(
        &self,
        artifact: &ArtifactTreeFile,
        range: ArtifactAppendRange,
        bytes: &[u8],
    ) -> ArtifactAppendOutcome {
        self.append_payload_exact_at(artifact, range, ArtifactWritePayload::raw(bytes))
    }

    fn append_payload_exact_at(
        &self,
        artifact: &ArtifactTreeFile,
        range: ArtifactAppendRange,
        payload: ArtifactWritePayload<'_>,
    ) -> ArtifactAppendOutcome {
        let owner = match self.operation_owner() {
            Ok(owner) => owner,
            Err(failure) => return ArtifactAppendOutcome::DeniedBeforeEffect(failure),
        };
        if range.byte_count() != payload.bytes().len() as u64 {
            return ArtifactAppendOutcome::DeniedBeforeEffect(ArtifactTreeFailure::structural(
                ArtifactTreeFailureKind::AccessLimitExceeded,
            ));
        }
        let coordination = match owner.begin_artifact_append_mutation(artifact.coordination_key()) {
            Ok(coordination) => coordination,
            Err(_) => {
                return ArtifactAppendOutcome::DeniedBeforeEffect(ArtifactTreeFailure::structural(
                    ArtifactTreeFailureKind::DeniedBeforeEffect,
                ));
            }
        };
        // One reserved path: the artifact's own coordination key.
        let key = coordination.paths()[0].as_str();
        let Some(cache) = owner.artifact_handles() else {
            return match self.open_appendable(&owner, artifact, key.to_owned()) {
                Ok(mut open) => self.append_open(&owner, &mut open, artifact, range, payload),
                Err(failure) => ArtifactAppendOutcome::DeniedBeforeEffect(failure),
            };
        };
        let (lease, cached) = cache.take_append(key);
        let mut open = match cached {
            Some(cached) => cached,
            None => match self.open_appendable(&owner, artifact, key.to_owned()) {
                Ok(open) => open,
                Err(failure) => return ArtifactAppendOutcome::DeniedBeforeEffect(failure),
            },
        };
        let outcome = self.append_open(&owner, &mut open, artifact, range, payload);
        if matches!(outcome, ArtifactAppendOutcome::Completed(_)) {
            cache.restore_append(lease, open);
        }
        outcome
    }

    /// Opens the artifact read-write and binds its owner-local mutation sequence.
    pub(super) fn open_appendable(
        &self,
        owner: &FilesystemMediaOwner,
        artifact: &ArtifactTreeFile,
        key: String,
    ) -> Result<CachedArtifactAppend, ArtifactTreeFailure> {
        let directory = self.open_directory(owner, &artifact.directory)?;
        let file = self.open_mutable_file(owner, &directory, &artifact.file_name)?;
        let sequence = file
            .try_clone()
            .map(cap_std::fs::File::into_std)
            .and_then(|sequence_file| owner.mutation_sequence_for(&sequence_file))
            .map_err(|error| {
                ArtifactTreeFailure::io(ArtifactTreeFailureKind::DeniedBeforeEffect, &error)
            })?;
        Ok(CachedArtifactAppend::new(key, file, sequence))
    }

    fn append_open(
        &self,
        owner: &FilesystemMediaOwner,
        open: &mut CachedArtifactAppend,
        artifact: &ArtifactTreeFile,
        range: ArtifactAppendRange,
        payload: ArtifactWritePayload<'_>,
    ) -> ArtifactAppendOutcome {
        let CachedArtifactAppend { file, sequence, .. } = open;
        let _sequence = sequence.lock();
        let length = match super::super::artifact_tree_effects::artifact_file_length(owner, file) {
            Ok(length) => length,
            Err(failure) => return ArtifactAppendOutcome::DeniedBeforeEffect(failure),
        };
        if length != range.offset() {
            return ArtifactAppendOutcome::DeniedBeforeEffect(ArtifactTreeFailure::structural(
                ArtifactTreeFailureKind::AccessLimitExceeded,
            ));
        }
        if let Err(error) = file.seek(SeekFrom::Start(range.offset())) {
            return ArtifactAppendOutcome::DeniedBeforeEffect(ArtifactTreeFailure::io(
                ArtifactTreeFailureKind::DeniedBeforeEffect,
                &error,
            ));
        }
        match super::exact_write_effect::execute(owner, file, payload.bytes()) {
            super::exact_write_effect::ExactWriteEffect::DeniedBeforeEffect(failure) => {
                ArtifactAppendOutcome::DeniedBeforeEffect(failure)
            }
            super::exact_write_effect::ExactWriteEffect::Indeterminate {
                failure,
                completed_bytes,
                operation,
            } => ArtifactAppendOutcome::Indeterminate(IndeterminateArtifactAppend::new(
                failure,
                owner.identity(),
                self.store,
                artifact.clone(),
                range,
                payload.receipt_digest(),
                completed_bytes,
                operation,
            )),
            super::exact_write_effect::ExactWriteEffect::Completed(operation) => {
                ArtifactAppendOutcome::Completed(CompletedArtifactAppend::new(
                    owner.identity(),
                    self.store,
                    artifact.clone(),
                    range,
                    payload.receipt_digest(),
                    operation,
                ))
            }
        }
    }
}
