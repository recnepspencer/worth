use super::*;
use worth_store_physical_format::integrity::PhysicalIntegrityValidationRecord;

impl PoolState {
    pub(super) fn advance_resident_generation(
        &mut self,
    ) -> Result<PhysicalResidentFrameGeneration, PhysicalResidencyDenial> {
        let generation = self.next_resident_generation;
        self.next_resident_generation = generation
            .checked_next()
            .ok_or(PhysicalResidencyDenial::AllocationFailed)?;
        Ok(generation)
    }

    pub(super) fn invalidate_all_integrity_validation(&mut self) {
        self.frames
            .values_mut()
            .for_each(FrameEntry::invalidate_integrity_validation);
    }
}

impl PoolInner {
    pub(in crate::physical_runtime::cache::staging) fn invalidate_integrity_validation_if(
        &self,
        key: PhysicalFrameKey,
        bytes: &Arc<crate::physical_runtime::cache::FrameBytes>,
        generation: PhysicalResidentFrameGeneration,
        expected: PhysicalIntegrityValidationRecord,
    ) {
        let state = self.lock();
        let Some(entry) = state.frames.get(&key.coordinate) else {
            return;
        };
        if entry.resident_generation != Some(generation) {
            return;
        }
        if matches!(&entry.state, FrameState::Resident(current) if Arc::ptr_eq(current, bytes)) {
            bytes.invalidate_validation(expected);
        }
    }

    pub(in crate::physical_runtime::cache::staging) fn commit_integrity_validation(
        &self,
        key: PhysicalFrameKey,
        bytes: &Arc<crate::physical_runtime::cache::FrameBytes>,
        generation: PhysicalResidentFrameGeneration,
        validation: PhysicalIntegrityValidationRecord,
    ) -> Result<(), super::super::integrity_validation::CleanFrameIntegrityValidationDenial> {
        use super::super::integrity_validation::CleanFrameIntegrityValidationDenial as Denial;

        let state = self.lock();
        if !state.accepting {
            return Err(Denial::PoolClosed);
        }
        let Some(entry) = state.frames.get(&key.coordinate) else {
            return Err(Denial::FrameNotResident);
        };
        // A committed candidate is dirty until checkpoint writeback, but its
        // bytes are exactly the bytes writeback will publish; validating them
        // is validating the frame readers see.
        if entry.dirty && entry.origin != FrameOrigin::Candidate {
            return Err(Denial::FrameDirty);
        }
        if entry.resident_generation != Some(generation) {
            return Err(Denial::FrameGenerationChanged);
        }
        match &entry.state {
            FrameState::Resident(current) if Arc::ptr_eq(current, bytes) => {}
            FrameState::Resident(_) => return Err(Denial::FrameBytesChanged),
            _ => return Err(Denial::FrameNotResident),
        }
        bytes.bind_validation(validation);
        Ok(())
    }

    pub(in crate::physical_runtime::cache::staging) fn integrity_validation(
        &self,
        key: PhysicalFrameKey,
        bytes: &Arc<crate::physical_runtime::cache::FrameBytes>,
        generation: PhysicalResidentFrameGeneration,
    ) -> Option<PhysicalIntegrityValidationRecord> {
        let state = self.lock();
        let entry = state.frames.get(&key.coordinate)?;
        if (entry.dirty && entry.origin != FrameOrigin::Candidate)
            || entry.resident_generation != Some(generation)
        {
            return None;
        }
        match &entry.state {
            FrameState::Resident(current) if Arc::ptr_eq(current, bytes) => bytes.validation(),
            _ => None,
        }
    }
}
