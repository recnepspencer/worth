use super::super::*;

impl PoolInner {
    pub(crate) fn publish_clean(
        &self,
        key: PhysicalFrameKey,
    ) -> Result<(), PhysicalResidencyDenial> {
        let mut state = self.lock();
        if !state.accepting {
            return Err(Self::deny(&mut state, PhysicalResidencyDenial::PoolClosed));
        }
        let Some(entry) = state.frames.get_mut(&key.coordinate) else {
            return Err(Self::deny(
                &mut state,
                PhysicalResidencyDenial::FrameNotDirty,
            ));
        };
        if !entry.dirty {
            return Err(Self::deny(
                &mut state,
                PhysicalResidencyDenial::FrameNotDirty,
            ));
        }
        if entry.writeback_claimed {
            return Err(Self::deny(
                &mut state,
                PhysicalResidencyDenial::WriteBackFrameAlreadyClaimed,
            ));
        }
        entry.dirty = false;
        let was_candidate = entry.origin.is_candidate();
        // A committed candidate's validated bytes are exactly the bytes now
        // published clean, at the same resident generation: a reader holding
        // its retained record keeps it across checkpoint writeback. Only a
        // `Candidate` can hold a record while dirty.
        if entry.origin != FrameOrigin::Candidate {
            entry.invalidate_integrity_validation();
        }
        if was_candidate {
            entry.origin = FrameOrigin::Fault;
        }
        if entry.artifact_posture == FrameArtifactPosture::CompleteCandidate {
            entry.artifact_posture = FrameArtifactPosture::CompleteResident;
        }
        state.accounting.mark_clean(was_candidate, false);
        Ok(())
    }
}

impl PoolInner {
    /// A complete-artifact candidate whose bytes are committed ahead of any
    /// file becomes readable through its artifact alias. It stays dirty and
    /// pinned by its lease until writeback publishes it clean.
    pub(crate) fn expose_committed_candidate(
        &self,
        key: PhysicalFrameKey,
    ) -> Result<(), PhysicalResidencyDenial> {
        let mut state = self.lock();
        if !state.accepting {
            return Err(Self::deny(&mut state, PhysicalResidencyDenial::PoolClosed));
        }
        let Some(entry) = state.frames.get_mut(&key.coordinate) else {
            return Err(Self::deny(
                &mut state,
                PhysicalResidencyDenial::FrameNotDirty,
            ));
        };
        if !entry.dirty || !entry.origin.is_candidate() {
            return Err(Self::deny(
                &mut state,
                PhysicalResidencyDenial::FrameNotDirty,
            ));
        }
        if entry.artifact_posture == FrameArtifactPosture::CompleteCandidate {
            entry.artifact_posture = FrameArtifactPosture::CompleteResident;
            self.changed.notify_all();
        }
        Ok(())
    }
}
