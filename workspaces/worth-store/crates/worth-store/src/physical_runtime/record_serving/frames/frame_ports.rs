use std::sync::Arc;

mod arena_reuse;
mod committed_frames;
#[cfg(feature = "certification-test-authority")]
mod observation;
#[cfg(feature = "certification-test-authority")]
pub use observation::{FramePortCounterObserver, FramePortCounterSnapshot};

use crate::physical_runtime::cache::staging::{
    ForegroundWriteAllocationGrant, FrameStaging, FrameStagingOwner, FrameWritebackCleanAuthority,
    MaintenanceAllocationGrant, OperationAllocationGrant, PhysicalDirtyGenerationCaptureSession,
    PhysicalDirtyGenerationCaptureStep, PhysicalOperationAllocationScope,
    PhysicalResidencyCounters, PhysicalResidencyDenial, PhysicalResidencyLimits,
    PhysicalResidencyShutdown, PhysicalWritebackClaim,
};
use worth_store_physical_format::{store_namespace::StableStoreIdentity, RecordFrameCoordinate};

pub(in crate::physical_runtime::record_serving) use super::candidate_frame_residency::{
    CandidateFrame, CandidateFrameCoordinate, CandidateFrameDeclaration,
    CandidateFrameFailurePosture, CandidateFramePublicationPort, CandidateFrameRole,
    CandidateFrameSet, CandidateFrameWriteFailure, RecoverableCandidateFrameWriteFailure,
    StoreCandidateFramePublicationSession,
};

use super::candidate_frame_publishers::{
    BoundedCandidateFramePublisher, CandidateFrameCounterCells,
};
use super::residency_observation::{
    PhysicalWritebackCounterCells, PhysicalWritebackCounterSnapshot,
};

#[derive(Clone)]
pub(in crate::physical_runtime) struct RecordFramePorts {
    pub(super) staging: FrameStaging,
    publisher: BoundedCandidateFramePublisher,
    writeback_clean: Arc<FrameWritebackCleanAuthority>,
    writeback_counters: Arc<PhysicalWritebackCounterCells>,
    resident_integrity_counters: Arc<crate::physical_runtime::ResidentAdmissionCounterCells>,
    #[cfg(feature = "certification-test-authority")]
    candidate_counters: Arc<CandidateFrameCounterCells>,
}

impl RecordFramePorts {
    pub(in crate::physical_runtime) fn store_identity(
        &self,
    ) -> worth_store_physical_format::store_namespace::StableStoreIdentity {
        self.staging.store_identity()
    }

    pub(in crate::physical_runtime) fn bounded(
        store: StableStoreIdentity,
        limits: PhysicalResidencyLimits,
    ) -> Result<Self, PhysicalResidencyDenial> {
        let (pool, candidate_clean, writeback_clean) =
            FrameStagingOwner::open(store, limits)?.into_parts();
        let candidate_clean = Arc::new(candidate_clean);
        let candidate_counters = Arc::new(CandidateFrameCounterCells::default());
        let writeback_counters = Arc::new(PhysicalWritebackCounterCells::default());
        let resident_integrity_counters =
            Arc::new(crate::physical_runtime::ResidentAdmissionCounterCells::default());
        Ok(Self {
            publisher: BoundedCandidateFramePublisher::new(
                pool.clone(),
                Arc::clone(&candidate_counters),
                candidate_clean,
            ),
            staging: pool,
            writeback_clean: Arc::new(writeback_clean),
            writeback_counters,
            resident_integrity_counters,
            #[cfg(feature = "certification-test-authority")]
            candidate_counters,
        })
    }

    pub(in crate::physical_runtime) fn frame_cache(
        &self,
    ) -> &Arc<crate::physical_runtime::cache::PhysicalFrameCache> {
        self.staging.frame_cache()
    }

    pub(in crate::physical_runtime::record_serving) const fn publisher(
        &self,
    ) -> &(dyn CandidateFramePublicationPort + Send + Sync) {
        &self.publisher
    }

    pub(in crate::physical_runtime) fn begin_operation(
        &self,
        scope: PhysicalOperationAllocationScope,
        bytes: std::num::NonZeroU64,
    ) -> Result<OperationAllocationGrant, PhysicalResidencyDenial> {
        self.staging.begin_operation(scope, bytes)
    }

    #[cfg(test)]
    pub(in crate::physical_runtime) fn restrict_recovery_operation_bytes(
        &self,
        ceiling: u64,
    ) -> Result<(), PhysicalResidencyDenial> {
        self.staging.restrict_recovery_operation_bytes(ceiling)
    }

    pub(in crate::physical_runtime) fn begin_foreground_write_operation(
        &self,
        bytes: std::num::NonZeroU64,
    ) -> Result<ForegroundWriteAllocationGrant, PhysicalResidencyDenial> {
        self.staging.begin_foreground_write_operation(bytes)
    }

    #[cfg(feature = "certification-test-authority")]
    pub(in crate::physical_runtime::record_serving) fn stage_in_place_replacement(
        &self,
        allocation: &ForegroundWriteAllocationGrant,
        coordinate: RecordFrameCoordinate,
        fill: impl FnOnce(&mut [u8]),
    ) -> Result<crate::physical_runtime::cache::staging::DirtyPhysicalFrame, PhysicalResidencyDenial>
    {
        let key = crate::physical_runtime::cache::staging::PhysicalFrameKey::new(
            self.store_identity(),
            coordinate,
        );
        self.staging
            .stage_in_place_replacement(allocation, key, fill)
    }

    pub(in crate::physical_runtime) fn begin_checkpoint_capture(
        &self,
    ) -> Result<PhysicalDirtyGenerationCaptureSession, PhysicalResidencyDenial> {
        self.staging.begin_dirty_generation_capture()
    }

    pub(in crate::physical_runtime) fn capture_checkpoint_slice(
        &self,
        session: PhysicalDirtyGenerationCaptureSession,
        allocation: MaintenanceAllocationGrant,
    ) -> Result<PhysicalDirtyGenerationCaptureStep, PhysicalResidencyDenial> {
        self.staging
            .capture_next_dirty_generation_slice(session, allocation)
    }

    pub(in crate::physical_runtime) fn checkpoint_capture_window(
        &self,
        session: &PhysicalDirtyGenerationCaptureSession,
        maximum: std::num::NonZeroU64,
    ) -> Result<MaintenanceAllocationGrant, PhysicalResidencyDenial> {
        self.staging
            .begin_dirty_generation_capture_allocation(session, maximum)
    }

    pub(in crate::physical_runtime) fn counters(&self) -> PhysicalResidencyCounters {
        self.staging.counters()
    }

    pub(in crate::physical_runtime) fn resident_integrity_counter_cells(
        &self,
    ) -> &crate::physical_runtime::ResidentAdmissionCounterCells {
        &self.resident_integrity_counters
    }

    pub(in crate::physical_runtime::record_serving) fn resident_integrity_counter_owner(
        &self,
    ) -> Arc<crate::physical_runtime::ResidentAdmissionCounterCells> {
        Arc::clone(&self.resident_integrity_counters)
    }

    pub(in crate::physical_runtime) fn resident_integrity_counters(
        &self,
    ) -> crate::physical_runtime::ResidentAdmissionCounters {
        self.resident_integrity_counters.snapshot()
    }

    pub(in crate::physical_runtime) fn invalidate_integrity_validation_for_runtime_transition(
        &self,
    ) {
        self.frame_cache()
            .invalidate_integrity_validation_for_runtime_transition();
        self.staging
            .invalidate_integrity_validation_for_runtime_transition();
    }

    pub(in crate::physical_runtime::record_serving) fn incarnation(
        &self,
    ) -> crate::physical_runtime::cache::staging::PhysicalResidencyIncarnation {
        self.staging.incarnation()
    }
    pub(in crate::physical_runtime) fn allocation_events(
        &self,
    ) -> crate::physical_runtime::cache::staging::PhysicalResidencyAllocationEventObserver {
        self.staging.allocation_events()
    }
    #[cfg(feature = "certification-test-authority")]
    pub(in crate::physical_runtime::record_serving) fn allocation_trace(
        &self,
    ) -> super::PhysicalResidencyAllocationTrace {
        super::PhysicalResidencyAllocationTrace::new(self.staging.allocation_events().trace())
    }
    pub(in crate::physical_runtime) fn writeback_counters(
        &self,
    ) -> PhysicalWritebackCounterSnapshot {
        self.writeback_counters.snapshot()
    }
    pub(in crate::physical_runtime) fn close(&self) -> PhysicalResidencyShutdown {
        self.staging.close()
    }

    #[cfg(feature = "certification-test-authority")]
    pub(in crate::physical_runtime::record_serving) fn drain_unpinned_clean_frames(&self) -> u64 {
        self.frame_cache().drain_unpinned_clean_frames()
    }

    pub(in crate::physical_runtime) fn invalidate_completed_clean_frames(
        &self,
        coordinates: &[RecordFrameCoordinate],
    ) -> u64 {
        for &coordinate in coordinates {
            self.frame_cache()
                .evict_clean(self.frame_cache().current_key(coordinate));
        }
        coordinates.len() as u64
    }

    pub(in crate::physical_runtime::record_serving) fn claim_writeback(
        &self,
        coordinate: RecordFrameCoordinate,
    ) -> Result<PhysicalWritebackClaim, PhysicalResidencyDenial> {
        let bytes = std::num::NonZeroU64::new(u64::from(coordinate.length()))
            .ok_or(PhysicalResidencyDenial::WriteBackExceedsDirtyPosture)?;
        let allocation = self.staging.begin_foreground_write_operation(bytes)?;
        let claim = self.staging.claim_writeback(
            allocation,
            crate::physical_runtime::cache::staging::PhysicalFrameKey::new(
                self.staging.store_identity(),
                coordinate,
            ),
        )?;
        #[cfg(any(test, feature = "certification-test-authority"))]
        crate::physical_runtime::barrier_trace::note_writeback_claim(&claim);
        Ok(claim)
    }

    pub(in crate::physical_runtime::record_serving) fn writeback_clean_authority(
        &self,
    ) -> &FrameWritebackCleanAuthority {
        &self.writeback_clean
    }

    pub(in crate::physical_runtime::record_serving) fn observe_writeback_attempt(&self) {
        self.writeback_counters.observe_attempt();
    }

    pub(in crate::physical_runtime::record_serving) fn observe_exact_writeback_receipt(&self) {
        self.writeback_counters.observe_exact_receipt();
    }

    pub(in crate::physical_runtime::record_serving) fn observe_retryable_writeback(&self) {
        self.writeback_counters.observe_retryable();
    }

    pub(in crate::physical_runtime::record_serving) fn observe_writeback_inspection(
        &self,
        indeterminate: bool,
    ) {
        self.writeback_counters
            .observe_inspection_required(indeterminate);
    }

    #[cfg(feature = "certification-test-authority")]
    pub(in crate::physical_runtime::record_serving) fn observer(&self) -> FramePortCounterObserver {
        FramePortCounterObserver {
            pool: self.staging.clone(),
            candidate_counters: Arc::clone(&self.candidate_counters),
        }
    }

    #[cfg(feature = "certification-test-authority")]
    pub(in crate::physical_runtime::record_serving) fn reject_next_candidate_publication(&self) {
        self.candidate_counters.reject_next_publication();
    }

    #[cfg(feature = "certification-test-authority")]
    pub(in crate::physical_runtime::record_serving) fn reject_next_candidate_retention(&self) {
        self.candidate_counters.reject_next_retention();
    }
}
