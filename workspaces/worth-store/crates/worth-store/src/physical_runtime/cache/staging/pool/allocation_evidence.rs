use super::super::observation::FinalAllocationEvidence;
use super::super::PhysicalResidencyAllocationEventSnapshot;
#[cfg(feature = "certification-test-authority")]
use super::super::PhysicalResidencyAllocationTrace;
use super::*;

impl PoolInner {
    pub(in crate::physical_runtime::cache::staging) fn allocation_event_snapshot(
        &self,
    ) -> PhysicalResidencyAllocationEventSnapshot {
        self.lock()
            .accounting
            .retirement_recorder()
            .snapshot(self.store, self.incarnation)
    }

    #[cfg(feature = "certification-test-authority")]
    pub(in crate::physical_runtime::cache::staging) fn allocation_event_trace(
        &self,
    ) -> PhysicalResidencyAllocationTrace {
        self.lock()
            .accounting
            .retirement_recorder()
            .trace(self.store, self.incarnation)
    }
}

impl Drop for PoolInner {
    fn drop(&mut self) {
        let state = self
            .state
            .get_mut()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        state.accounting.release_all_allocations();
        let events = state.accounting.retirement_recorder();
        let final_evidence = FinalAllocationEvidence {
            snapshot: events.snapshot(self.store, self.incarnation),
            #[cfg(feature = "certification-test-authority")]
            trace: events.trace(self.store, self.incarnation),
        };
        let _ = self.final_allocation_evidence.set(final_evidence);
    }
}
