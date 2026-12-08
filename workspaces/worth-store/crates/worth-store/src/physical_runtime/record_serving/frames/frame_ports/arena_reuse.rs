use crate::physical_runtime::cache::staging::{
    ArenaReuseBarrier, PhysicalFrameKey, PhysicalResidencyDenial, WritebackFenceDrainDenial,
};
use worth_store_physical_format::{
    ArenaExtentFrameIdentity, ExtentAllocationGeneration, ExtentArenaRange,
};

use super::RecordFramePorts;

impl RecordFramePorts {
    pub(in crate::physical_runtime::record_serving) fn drain_writeback_fence(
        &self,
        range: ExtentArenaRange,
        barrier: ArenaReuseBarrier,
        reuse: ExtentAllocationGeneration,
    ) -> Result<ArenaExtentFrameIdentity, WritebackFenceDrainDenial> {
        let res = self.staging.drain_writeback_fence(range, barrier, reuse);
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
        self.staging
            .drain_recovered_cancelled_fence(range, barrier, covered_at)
    }

    pub(in crate::physical_runtime) fn seed_arena_generation_floor(
        &self,
        floor: ExtentAllocationGeneration,
    ) {
        self.staging.seed_arena_generation_floor(floor);
    }

    pub(in crate::physical_runtime::record_serving) fn require_arena_frame_identity(
        &self,
        key: PhysicalFrameKey,
        expected: ArenaExtentFrameIdentity,
    ) -> Result<(), PhysicalResidencyDenial> {
        let res = self.staging.require_arena_frame_identity(key, expected);
        #[cfg(any(test, feature = "certification-test-authority"))]
        crate::physical_runtime::barrier_trace::note_stale_frame(expected, &res);
        res
    }

    #[cfg(feature = "certification-test-authority")]
    pub(in crate::physical_runtime) fn certification_active_arena_generation(
        &self,
        range: ExtentArenaRange,
    ) -> ExtentAllocationGeneration {
        self.staging.active_arena_generation(range)
    }
}
