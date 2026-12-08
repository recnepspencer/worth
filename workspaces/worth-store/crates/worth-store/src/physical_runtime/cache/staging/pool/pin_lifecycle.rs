use super::*;
use crate::physical_runtime::cache::FrameCacheDenial;

impl FrameStaging {
    pub(in crate::physical_runtime) fn record_pin_pressure(
        &self,
        scope: PhysicalOperationAllocationScope,
        denial: FrameCacheDenial,
    ) -> PhysicalResidencyDenial {
        self.inner
            .pin_pressure(&mut self.inner.lock(), scope, denial)
    }
}

impl PoolInner {
    pub(super) fn pin_pressure(
        &self,
        state: &mut PoolState,
        scope: PhysicalOperationAllocationScope,
        denial: FrameCacheDenial,
    ) -> PhysicalResidencyDenial {
        let (dimension, current, limit) = match denial {
            FrameCacheDenial::PinLeasesExceeded { current, limit } => {
                (PhysicalResidencyDimension::PinLeases, current, limit)
            }
            FrameCacheDenial::PinnedFramesExceeded { current, limit } => {
                (PhysicalResidencyDimension::PinnedFrames, current, limit)
            }
            _ => unreachable!("only pin limit denials carry pin pressure"),
        };
        self.pressure(
            state,
            PhysicalResidencyPressureDemand {
                authority: super::super::ResidencyLimitAuthority::ScopedReservationCeiling,
                dimension,
                scope,
                requested: 1,
                current: u64::from(current),
                limit: u64::from(limit),
            },
        )
    }

    pub(super) fn pin_resident_frame(
        self: &Arc<Self>,
        state: &mut PoolState,
        scope: PhysicalOperationAllocationScope,
        key: PhysicalFrameKey,
    ) -> Result<PhysicalFrameLease, PhysicalResidencyDenial> {
        let entry = state
            .frames
            .get(&key.coordinate)
            .expect("a classified resident frame remains indexed");
        let bytes = match &entry.state {
            FrameState::Resident(bytes) => Arc::clone(bytes),
            _ => {
                return Err(Self::deny(state, PhysicalResidencyDenial::FrameNotResident));
            }
        };
        let resident_generation = entry
            .resident_generation
            .expect("a resident frame has an installed byte-image generation");
        let was_unpinned = entry.pins == 0;
        self.cache
            .budget
            .pins
            .acquire(was_unpinned)
            .map_err(|denial| self.pin_pressure(state, scope, denial))?;
        state
            .frames
            .get_mut(&key.coordinate)
            .expect("classified resident frame remains indexed")
            .pins += 1;
        state.accounting.pin(was_unpinned);
        Ok(PhysicalFrameLease {
            armed: true,
            owner: Arc::clone(self),
            key,
            bytes,
            resident_generation,
        })
    }

    pub(crate) fn release_pin(&self, key: PhysicalFrameKey) {
        let mut state = self.lock();
        let Some(entry) = state.frames.get_mut(&key.coordinate) else {
            return;
        };
        if entry.pins == 0 {
            return;
        }
        entry.pins -= 1;
        let became_unpinned = entry.pins == 0;
        state.accounting.unpin(became_unpinned);
        state.release_materialized_frame(key.coordinate);
    }
}

impl PoolState {
    pub(super) fn release_materialized_frame(&mut self, coordinate: RecordFrameCoordinate) {
        let releasable = self
            .frames
            .get(&coordinate)
            .is_some_and(|entry| !entry.dirty && entry.pins == 0 && !entry.writeback_claimed);
        if releasable {
            let removed = self
                .frames
                .remove(&coordinate)
                .expect("settled frame exists");
            self.accounting.remove_frame(removed.accounting_removal());
        }
    }
}
