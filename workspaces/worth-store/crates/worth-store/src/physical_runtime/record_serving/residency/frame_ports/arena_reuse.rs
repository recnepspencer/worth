use worth_store_buffer_pool::{
    ArenaReuseBarrier, PhysicalFrameKey, PhysicalResidencyDenial, WritebackFenceDrainDenial,
};
use worth_store_physical_format::{
    ArenaExtentFrameIdentity, ExtentAllocationGeneration, ExtentArenaRange,
};

use super::RecordFramePorts;
use crate::physical_runtime::cache::FrameCacheDenial;

impl RecordFramePorts {
    pub(in crate::physical_runtime::record_serving) fn drain_writeback_fence(
        &self,
        range: ExtentArenaRange,
        barrier: ArenaReuseBarrier,
        reuse: ExtentAllocationGeneration,
    ) -> Result<ArenaExtentFrameIdentity, WritebackFenceDrainDenial> {
        let res = self.pool.drain_writeback_fence(range, barrier, reuse);
        let res = res.and_then(|identity| {
            self.frame_cache
                .invalidate_extent_range(identity.range(), identity.generation())
                .map_err(cache_fence_denial)?;
            Ok(identity)
        });
        #[cfg(any(test, feature = "certification-test-authority"))]
        crate::physical_runtime::barrier_trace::note_fence_drain(range, &res);
        res
    }

    pub(in crate::physical_runtime::record_serving) fn drain_recovered_cancelled_fence(
        &self,
        range: ExtentArenaRange,
        barrier: ArenaReuseBarrier,
        covered_at: ExtentAllocationGeneration,
    ) -> Result<ArenaExtentFrameIdentity, WritebackFenceDrainDenial> {
        let identity = self
            .pool
            .drain_recovered_cancelled_fence(range, barrier, covered_at)?;
        self.frame_cache
            .invalidate_recovered_extent_range(range, covered_at)
            .map_err(cache_fence_denial)?;
        Ok(identity)
    }

    pub(in crate::physical_runtime) fn seed_arena_generation_floor(
        &self,
        floor: ExtentAllocationGeneration,
    ) {
        self.pool.seed_arena_generation_floor(floor);
        self.frame_cache.seed_generation_floor(floor);
    }

    pub(in crate::physical_runtime::record_serving) fn require_arena_frame_identity(
        &self,
        key: PhysicalFrameKey,
        expected: ArenaExtentFrameIdentity,
    ) -> Result<(), PhysicalResidencyDenial> {
        let res = self.pool.require_arena_frame_identity(key, expected);
        #[cfg(any(test, feature = "certification-test-authority"))]
        crate::physical_runtime::barrier_trace::note_stale_frame(expected, &res);
        res
    }

    #[cfg(feature = "certification-test-authority")]
    pub(in crate::physical_runtime) fn certification_active_arena_generation(
        &self,
        range: ExtentArenaRange,
    ) -> ExtentAllocationGeneration {
        self.pool.active_arena_generation(range)
    }
}

fn cache_fence_denial(denial: FrameCacheDenial) -> WritebackFenceDrainDenial {
    match denial {
        FrameCacheDenial::GenerationMismatch { current, requested } => {
            WritebackFenceDrainDenial::GenerationNotAdvanced {
                proposed: requested,
                active: current,
            }
        }
        _ => WritebackFenceDrainDenial::FrameBusy(PhysicalResidencyDenial::StaleArenaGeneration),
    }
}
