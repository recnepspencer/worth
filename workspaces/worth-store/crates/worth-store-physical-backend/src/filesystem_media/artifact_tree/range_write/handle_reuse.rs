//! Range writes into an existing artifact through the owner's range write
//! slot (`ArtifactHandleCaches`).
//!
//! A checkpoint writes many frames into the same extent arena one after the
//! other. Opening the file for each of them costs a directory open, a file
//! open, a handle duplication and an identity query, and on a filesystem that
//! inspects a file again after it was written that open also waits for the
//! inspection. The slot keeps the file a completed write used, so the next
//! write to the same artifact reopens nothing. It follows the append slot's
//! lifecycle: only a completed write returns its handle; a denied or
//! indeterminate write closes it; every mutation admitted with a related path,
//! every mutation admitted without paths, lost ownership and close empty the
//! slot first; and nothing is cached while a fault schedule is installed.
//! A range write renames, removes and truncates nothing, so it keeps the slot.
//! `specs/lean/range_write_handle` proves the slots hold only current files
//! and that cached and open-per-write runs write the same bytes.

use super::super::append_handle::CachedArtifactAppend;
use super::super::ArtifactHandleCaches;
use super::{
    ArtifactRangeWriteOutcome, ArtifactRangeWritePosture, ArtifactRangeWriteRequest,
    ArtifactTreeFailure, ArtifactTreeFailureKind, ArtifactTreeMedia,
};

impl ArtifactTreeMedia<'_> {
    /// The range slot `request` goes through; `None` for a candidate prefix
    /// write and while a fault schedule is installed.
    pub(super) fn range_slot(
        &self,
        request: ArtifactRangeWriteRequest<'_>,
    ) -> Option<&ArtifactHandleCaches> {
        self.owner
            .artifact_handles()
            .filter(|_| request.reuses_handle())
    }

    /// Writes `request` through the range slot's handle when it names the
    /// same artifact, opening and caching one otherwise.
    pub(super) fn write_exact_reusing_handle(
        &self,
        cache: &ArtifactHandleCaches,
        request: ArtifactRangeWriteRequest<'_>,
        end: u64,
    ) -> ArtifactRangeWriteOutcome {
        let key = request.artifact.coordination_key();
        let _coordination = match self.owner.begin_artifact_range_write_mutation(key.clone()) {
            Ok(coordination) => coordination,
            Err(_) => {
                return ArtifactRangeWriteOutcome::DeniedBeforeEffect(
                    ArtifactTreeFailure::structural(ArtifactTreeFailureKind::DeniedBeforeEffect),
                );
            }
        };
        let (lease, cached) = cache.take_range(&key);
        let mut open = match cached {
            Some(cached) => cached,
            None => match self.open_appendable(request.artifact, key) {
                Ok(open) => open,
                Err(failure) => return ArtifactRangeWriteOutcome::DeniedBeforeEffect(failure),
            },
        };
        let outcome = self.write_open(&mut open, request, end);
        if matches!(outcome, ArtifactRangeWriteOutcome::Completed(_)) {
            cache.restore_range(lease, open);
        }
        outcome
    }

    fn write_open(
        &self,
        open: &mut CachedArtifactAppend,
        request: ArtifactRangeWriteRequest<'_>,
        end: u64,
    ) -> ArtifactRangeWriteOutcome {
        let CachedArtifactAppend { file, sequence, .. } = open;
        let _sequence = sequence.lock();
        if let Err(failure) = self.position_write_target(request, end, file) {
            return ArtifactRangeWriteOutcome::DeniedBeforeEffect(failure);
        }
        let effect = super::super::exact_write_effect::execute(self.owner, file, request.bytes);
        self.settle_exact_write(request, file, effect)
    }
}

impl ArtifactRangeWriteRequest<'_> {
    /// Whether the write goes through the range slot: a write of bytes into an
    /// existing artifact. A candidate prefix write verifies the file's whole
    /// prefix first and opens its own handle.
    pub(super) const fn reuses_handle(self) -> bool {
        match self.posture {
            ArtifactRangeWritePosture::ExistingRange
            | ArtifactRangeWritePosture::AppendAtEof
            | ArtifactRangeWritePosture::ArenaRange => true,
            ArtifactRangeWritePosture::CandidatePrefix => false,
        }
    }
}
