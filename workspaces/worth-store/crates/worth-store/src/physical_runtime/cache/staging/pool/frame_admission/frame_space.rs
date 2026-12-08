use super::super::*;

impl PoolInner {
    pub(in crate::physical_runtime::cache::staging::pool) fn reserve_frame_space(
        &self,
        state: &mut PoolState,
        scope: PhysicalOperationAllocationScope,
        bytes: u64,
    ) -> Result<(), PhysicalResidencyDenial> {
        if !state.accepting {
            return Err(Self::deny(state, PhysicalResidencyDenial::PoolClosed));
        }
        self.cache
            .budget
            .pins
            .check(true)
            .map_err(|denial| self.pin_pressure(state, scope, denial))?;
        if self.frame_space_required(state, bytes) {
            let demand = self.frame_space_pressure(state, scope, bytes);
            return Err(self.pressure(state, demand));
        }
        self.cache
            .budget
            .pins
            .acquire(true)
            .map_err(|denial| self.pin_pressure(state, scope, denial))
    }

    fn frame_space_required(&self, state: &PoolState, bytes: u64) -> bool {
        state.accounting.resident_bytes().saturating_add(bytes) > self.limits.resident_bytes()
            || state.accounting.frame_entries() >= self.limits.frame_entries()
            || self.current_admitted_bytes(state).saturating_add(bytes) > self.limits.total_bytes()
    }

    fn frame_space_pressure(
        &self,
        state: &PoolState,
        scope: PhysicalOperationAllocationScope,
        bytes: u64,
    ) -> PhysicalResidencyPressureDemand {
        if state.accounting.frame_entries() >= self.limits.frame_entries() {
            PhysicalResidencyPressureDemand {
                authority: crate::physical_runtime::cache::staging::ResidencyLimitAuthority::ScopedReservationCeiling,
                dimension: PhysicalResidencyDimension::FrameEntries,
                scope,
                requested: 1,
                current: u64::from(state.accounting.frame_entries()),
                limit: u64::from(self.limits.frame_entries()),
            }
        } else if state.accounting.resident_bytes().saturating_add(bytes)
            > self.limits.resident_bytes()
        {
            PhysicalResidencyPressureDemand {
                authority: crate::physical_runtime::cache::staging::ResidencyLimitAuthority::ScopedReservationCeiling,
                dimension: PhysicalResidencyDimension::ResidentBytes,
                scope,
                requested: bytes,
                current: state.accounting.resident_bytes(),
                limit: self.limits.resident_bytes(),
            }
        } else {
            PhysicalResidencyPressureDemand {
                authority: crate::physical_runtime::cache::staging::ResidencyLimitAuthority::ScopedReservationCeiling,
                dimension: PhysicalResidencyDimension::TotalBytes,
                scope,
                requested: bytes,
                current: self.current_admitted_bytes(state),
                limit: self.limits.total_bytes(),
            }
        }
    }
}
