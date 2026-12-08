use super::{
    integrity_validation::PhysicalResidentFrameGeneration, DirtyPhysicalFrame,
    ForegroundWriteAllocationGrant, MaintenanceAllocationGrant, OperationAllocationGrant,
    PhysicalCandidateBatchAdmission, PhysicalCandidateBatchReservation,
    PhysicalCandidateFrameReservation, PhysicalDirtyFrameBasis, PhysicalDirtyGeneration,
    PhysicalDirtyGenerationCaptureSession, PhysicalDirtyGenerationCaptureStep,
    PhysicalDirtyGenerationSlice, PhysicalFrameLease, PhysicalFrameRemoval,
    PhysicalOperationAllocationScope, PhysicalResidencyAccounting,
    PhysicalResidencyActualAllocationUnits, PhysicalResidencyAllocationActualization,
    PhysicalResidencyAllocationEventObserver, PhysicalResidencyCounters, PhysicalResidencyDenial,
    PhysicalResidencyDimension, PhysicalResidencyLimits, PhysicalResidencyPressureDemand,
    PhysicalResidencyPressureDenial, PhysicalResidencyRequestedAllocationUnits,
    PhysicalResidencyShutdown, PhysicalWritebackClaim,
};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, MutexGuard},
};
use worth_store_physical_format::{
    store_namespace::StableStoreIdentity, RecordArtifactFile, RecordFrameCoordinate,
};

mod allocation_evidence;
mod candidate_admission;
mod dirty_generation_capture;
mod frame_admission;
mod frame_table;
mod integrity_validation;
mod operation_accounting;
mod pin_lifecycle;
mod public_api;
#[cfg(test)]
mod recovery_admission;
mod retirement;
mod staged_read;
mod writeback_claim;
mod writeback_fence_drain;
#[cfg(feature = "certification-test-authority")]
pub use writeback_fence_drain::{
    certification_set_m10_skip_inflight_check, certification_set_m10_skip_stale_gen_check,
    certification_set_m9_skip_barrier_incomplete,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PhysicalFrameKey {
    store: StableStoreIdentity,
    coordinate: RecordFrameCoordinate,
}

impl PhysicalFrameKey {
    pub const fn new(store: StableStoreIdentity, coordinate: RecordFrameCoordinate) -> Self {
        Self { store, coordinate }
    }
    pub const fn store(self) -> StableStoreIdentity {
        self.store
    }
    pub const fn coordinate(self) -> RecordFrameCoordinate {
        self.coordinate
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PhysicalCandidateFrameKey {
    frame: PhysicalFrameKey,
    coverage: PhysicalCandidateFrameCoverage,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum PhysicalCandidateFrameCoverage {
    Fragment,
    CompleteArtifact,
}

impl PhysicalCandidateFrameKey {
    pub const fn fragment(frame: PhysicalFrameKey) -> Self {
        Self {
            frame,
            coverage: PhysicalCandidateFrameCoverage::Fragment,
        }
    }

    pub const fn complete_artifact(frame: PhysicalFrameKey) -> Option<Self> {
        if frame.coordinate().offset() != 0 {
            return None;
        }
        Some(Self {
            frame,
            coverage: PhysicalCandidateFrameCoverage::CompleteArtifact,
        })
    }

    pub const fn frame_key(self) -> PhysicalFrameKey {
        self.frame
    }

    const fn is_complete_artifact(self) -> bool {
        matches!(
            self.coverage,
            PhysicalCandidateFrameCoverage::CompleteArtifact
        )
    }
}

#[derive(Debug, Clone)]
pub struct FrameStaging {
    pub(crate) inner: Arc<PoolInner>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PhysicalResidencyIncarnation(u64);

impl PhysicalResidencyIncarnation {
    fn next() -> Option<Self> {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        {
            let update_counter = &NEXT;
            let mut current = update_counter.load(std::sync::atomic::Ordering::Relaxed);
            loop {
                let next_value = current.checked_add(1);
                let Some(updated_value) = next_value else {
                    break Err(current);
                };
                match update_counter.compare_exchange_weak(
                    current,
                    updated_value,
                    std::sync::atomic::Ordering::Relaxed,
                    std::sync::atomic::Ordering::Relaxed,
                ) {
                    Ok(previous) => break Ok(previous),
                    Err(reloaded_value) => current = reloaded_value,
                }
            }
        }
        .ok()
        .map(Self)
    }

    pub const fn get(self) -> u64 {
        self.0
    }
}

#[derive(Debug)]
pub(crate) struct PoolInner {
    store: StableStoreIdentity,
    incarnation: PhysicalResidencyIncarnation,
    limits: PhysicalResidencyLimits,
    cache: Arc<crate::physical_runtime::cache::PhysicalFrameCache>,
    state: Mutex<PoolState>,
    final_allocation_evidence:
        Arc<std::sync::OnceLock<super::observation::FinalAllocationEvidence>>,
}

#[derive(Debug)]
struct PoolState {
    frames: frame_table::FrameTable,
    accounting: PhysicalResidencyAccounting,
    loading_frames: u32,
    next_resident_generation: PhysicalResidentFrameGeneration,
    active_candidate_publications: u32,
    recovery_operation_bytes_ceiling: Option<u64>,
    dirty_generation: PhysicalDirtyGeneration,
    accepting: bool,
    closed: bool,
}

#[derive(Debug)]
struct FrameEntry {
    state: FrameState,
    origin: FrameOrigin,
    allocation_scope: PhysicalOperationAllocationScope,
    pins: u32,
    dirty: bool,
    dirty_generation: Option<PhysicalDirtyGeneration>,
    writeback_claimed: bool,
    bytes: u64,
    artifact_posture: FrameArtifactPosture,
    resident_generation: Option<PhysicalResidentFrameGeneration>,
    /// The arena allocation generation at admission; the range is the coordinate.
    arena_generation: Option<worth_store_physical_format::ExtentAllocationGeneration>,
}

fn arena_range(
    coordinate: RecordFrameCoordinate,
) -> Option<worth_store_physical_format::ExtentArenaRange> {
    crate::physical_runtime::cache::FrameKey::new(
        coordinate,
        worth_store_physical_format::ExtentAllocationGeneration::OPENED,
    )
    .extent_range()
}

impl FrameEntry {
    fn accounting_removal(&self) -> PhysicalFrameRemoval {
        PhysicalFrameRemoval::new(self.allocation_scope, self.bytes, self.pins)
            .with_dirty(self.dirty)
            .with_candidate(self.origin.is_candidate())
    }

    fn arena_identity(
        &self,
        coordinate: RecordFrameCoordinate,
    ) -> Option<worth_store_physical_format::ArenaExtentFrameIdentity> {
        let range = arena_range(coordinate)?;
        let generation = self.arena_generation?;
        Some(worth_store_physical_format::ArenaExtentFrameIdentity::new(
            range, generation,
        ))
    }

    fn invalidate_integrity_validation(&mut self) {
        if let FrameState::Resident(bytes) = &self.state {
            bytes.clear_validation();
        }
    }
}

#[derive(Debug)]
enum FrameState {
    CandidateReserved,
    Resident(Arc<crate::physical_runtime::cache::FrameBytes>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FrameOrigin {
    Fault,
    Candidate,
    #[cfg(any(test, feature = "certification-test-authority"))]
    DirtyReplacement,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FrameArtifactPosture {
    Fragment,
    CompleteCandidate,
    CompleteResident,
}

impl FrameOrigin {
    const fn is_candidate(self) -> bool {
        match self {
            Self::Fault => false,
            Self::Candidate => true,
            #[cfg(any(test, feature = "certification-test-authority"))]
            Self::DirtyReplacement => true,
        }
    }

    const fn writeback_range_posture(
        self,
        coordinate: RecordFrameCoordinate,
    ) -> crate::physical_runtime::cache::staging::PhysicalWritebackRangePosture {
        if matches!(self, Self::Candidate) && coordinate.offset() > 0 {
            crate::physical_runtime::cache::staging::PhysicalWritebackRangePosture::CandidateArtifactTail
        } else {
            crate::physical_runtime::cache::staging::PhysicalWritebackRangePosture::ExistingRange
        }
    }
}

impl PoolInner {
    pub(crate) const fn store_identity(&self) -> StableStoreIdentity {
        self.store
    }

    pub(crate) const fn incarnation(&self) -> PhysicalResidencyIncarnation {
        self.incarnation
    }

    pub(crate) fn counters(&self) -> PhysicalResidencyCounters {
        self.lock()
            .accounting
            .snapshot()
            .with_cache(self.cache.activity())
    }

    fn lock(&self) -> MutexGuard<'_, PoolState> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub(crate) fn validate_key(
        &self,
        key: PhysicalFrameKey,
    ) -> Result<(), PhysicalResidencyDenial> {
        if key.store != self.store {
            return Err(PhysicalResidencyDenial::WrongStore);
        }
        if key.coordinate.length() as u64 > self.limits.resident_bytes() {
            return Err(PhysicalResidencyDenial::FrameLargerThanResidentBudget);
        }
        Ok(())
    }

    pub(crate) fn actualize_allocation(
        &self,
        actualization: PhysicalResidencyAllocationActualization,
    ) {
        self.lock().accounting.actualize_allocation(actualization);
    }

    pub(crate) fn record_denial(&self, denial: PhysicalResidencyDenial) -> PhysicalResidencyDenial {
        Self::deny(&mut self.lock(), denial)
    }

    fn current_admitted_bytes(&self, state: &PoolState) -> u64 {
        state.accounting.admitted_bytes()
    }

    fn pressure(
        &self,
        state: &mut PoolState,
        demand: PhysicalResidencyPressureDemand,
    ) -> PhysicalResidencyDenial {
        state
            .accounting
            .deny_dimension(demand.dimension, demand.scope, demand.requested);
        PhysicalResidencyDenial::Pressure(PhysicalResidencyPressureDenial::new(
            self.store,
            self.incarnation,
            demand,
        ))
    }

    fn deny(state: &mut PoolState, denial: PhysicalResidencyDenial) -> PhysicalResidencyDenial {
        state.accounting.deny();
        denial
    }
}

impl PhysicalCandidateFrameReservation {
    pub(crate) fn new(
        owner: Arc<PoolInner>,
        candidate: PhysicalCandidateFrameKey,
        scope: PhysicalOperationAllocationScope,
    ) -> Self {
        Self {
            owner,
            candidate,
            scope,
            armed: true,
        }
    }
}
