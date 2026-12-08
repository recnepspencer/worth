//! Existing accounting effects separated from their prepared recorder evidence.
use super::PhysicalResidencyAccounting;
use crate::physical_runtime::cache::staging::{
    PhysicalOperationAllocationScope, PhysicalResidencyRetirementDenial as Denial,
};

impl PhysicalResidencyAccounting {
    pub(crate) fn retirement_recorder(
        &mut self,
    ) -> &mut super::super::PhysicalResidencyAllocationEventRecorder {
        &mut self.events
    }

    pub(crate) fn check_pin_retirement(&self, last_pin: bool) -> Result<(), Denial> {
        if self.counters.pin_leases == 0 || (last_pin && self.counters.pinned_frames == 0) {
            return Err(Denial::AccountingMismatch);
        }
        Ok(())
    }

    pub(crate) fn release_pin_counters(&mut self, last_pin: bool) {
        self.counters.pin_leases -= 1;
        self.cache_budget.pins.release(u32::from(last_pin), 1);
        if last_pin {
            self.counters.pinned_frames -= 1;
        }
    }

    pub(crate) fn check_operation_retirement(
        &self,
        scope: PhysicalOperationAllocationScope,
        bytes: u64,
    ) -> Result<(), Denial> {
        if self.counters.active_operation_bytes < bytes
            || self.counters.operation_scope_bytes[scope.index()] < bytes
        {
            return Err(Denial::AccountingMismatch);
        }
        Ok(())
    }

    pub(crate) fn release_operation_counters(
        &mut self,
        scope: PhysicalOperationAllocationScope,
        bytes: u64,
    ) {
        self.counters.active_operation_bytes -= bytes;
        self.counters.operation_scope_bytes[scope.index()] -= bytes;
    }
}
