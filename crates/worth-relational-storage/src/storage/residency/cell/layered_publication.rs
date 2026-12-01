//! A layered publication replaces this cold cell with a new layered one.
use super::*;
use crate::storage::residency::layered_region::{LayeredEdit, LayeredRegion};
use crate::storage::residency::RegionContentFailure;

impl RelationalRegionResidency {
    /// A cold cell whose source layers in-memory members over a durable base.
    pub fn is_layered(&self) -> bool {
        let state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        state
            .physical
            .as_ref()
            .and_then(|physical| physical.source())
            .is_some_and(|source| source.durable_base().is_some())
    }

    /// Publishes `edit` over this cold cell as a new layered cold cell, bound
    /// to the same pool with its overlay bytes charged; an overlay the pool
    /// cannot fund refuses typed `MemoryExhausted`.
    pub(in crate::internal_port::storage::residency) fn publish_layered(
        self: &Arc<Self>,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        edit: LayeredEdit<'_>,
    ) -> Result<(Arc<Self>, LayeredRegion), RegionContentFailure> {
        let failure = |cause| RegionContentFailure::Storage(self.failure(cause));
        let unavailable = || failure(Cause::SourceUnavailable);
        let (Some(cold), Some(binding)) = (self.backing.as_ref(), self.working_set.get()) else {
            return Err(unavailable());
        };
        let source = self
            .state
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .physical
            .as_ref()
            .and_then(|physical| physical.source())
            .cloned()
            .ok_or_else(unavailable)?;
        let pool = (&binding.accountant, binding.pool);
        let layered = (cold.readmission.layered)(cold, &source, edit, pool, execution)?;
        let cell = Self::cold(layered.cold.clone()).map_err(RegionContentFailure::Storage)?;
        let charge = binding
            .accountant
            .reserve(
                binding.pool,
                layered.custody.overlay_bytes(),
                std::ptr::null(),
            )
            .map_err(|_| failure(Cause::MemoryExhausted))?;
        layered.custody.hold(charge);
        cell.bind_working_set(&binding.accountant, binding.pool)
            .map_err(|_| unavailable())?;
        Ok((cell, layered))
    }
}
