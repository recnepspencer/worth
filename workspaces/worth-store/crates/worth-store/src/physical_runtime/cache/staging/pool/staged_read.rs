use super::*;

impl FrameStaging {
    pub(in crate::physical_runtime) fn pin_staged_exact(
        &self,
        allocation: &OperationAllocationGrant,
        key: PhysicalFrameKey,
    ) -> Result<Option<PhysicalFrameLease>, PhysicalResidencyDenial> {
        let scope = self.allocation_scope(allocation)?;
        let mut state = self.inner.lock();
        if !state.accepting {
            return Err(PhysicalResidencyDenial::PoolClosed);
        }
        let Some(entry) = state.frames.get(&key.coordinate) else {
            return Ok(None);
        };
        if !entry.dirty || !matches!(entry.state, FrameState::Resident(_)) {
            return Ok(None);
        }
        self.inner
            .pin_resident_frame(&mut state, scope, key)
            .map(Some)
    }

    pub(in crate::physical_runtime) fn pin_staged_complete(
        &self,
        allocation: &OperationAllocationGrant,
        artifact: RecordArtifactFile,
        limit: std::num::NonZeroU32,
    ) -> Result<Option<PhysicalFrameLease>, PhysicalResidencyDenial> {
        let scope = self.allocation_scope(allocation)?;
        let mut state = self.inner.lock();
        if !state.accepting {
            return Err(PhysicalResidencyDenial::PoolClosed);
        }
        let Some(coordinate) = state.frames.staged_coordinate(artifact) else {
            return Ok(None);
        };
        let entry = state
            .frames
            .get(&coordinate)
            .expect("indexed candidate frame");
        if !entry.dirty || entry.artifact_posture != FrameArtifactPosture::CompleteResident {
            return Ok(None);
        }
        if coordinate.length() > limit.get() {
            return Err(PhysicalResidencyDenial::FrameLengthMismatch);
        }
        let key = PhysicalFrameKey::new(self.store_identity(), coordinate);
        self.inner
            .pin_resident_frame(&mut state, scope, key)
            .map(Some)
    }
}
