mod denial;
mod dirty_generation;
mod integrity_validation;
mod lease;
mod limits;
mod observation;
mod operation_allocation;
mod pool;
mod pool_ownership;
mod pressure;
mod retirement;
mod work_kind;
mod writeback_fence;
mod writeback_range_posture;

pub use denial::PhysicalResidencyDenial;
pub(crate) use dirty_generation::{
    PhysicalDirtyFrameBasis, PhysicalDirtyGeneration, PhysicalDirtyGenerationCaptureCompletion,
    PhysicalDirtyGenerationCaptureSession, PhysicalDirtyGenerationCaptureStep,
    PhysicalDirtyGenerationSlice,
};
pub(crate) use integrity_validation::{
    CleanFrameIntegrityValidationDenial, PhysicalResidentFrameGeneration,
};
pub use lease::{DirtyPhysicalFrame, PhysicalFrameLease, PhysicalWritebackClaim};
pub(crate) use lease::{
    PhysicalCandidateBatchAdmission, PhysicalCandidateBatchReservation,
    PhysicalCandidateFrameReservation,
};
pub(crate) use limits::PhysicalResidencyLimitsAdmissionDenial;
pub use limits::{
    PhysicalOperationAllocationScope, PhysicalResidencyDimension, PhysicalResidencyLimits,
};
pub(in crate::physical_runtime::cache::staging) use observation::{
    PhysicalFrameRemoval, PhysicalResidencyAccounting, PhysicalResidencyActualAllocationUnits,
    PhysicalResidencyAllocationActualization, PhysicalResidencyAllocationEventRecorder,
    PhysicalResidencyRequestedAllocationUnits,
};
#[cfg(feature = "certification-test-authority")]
pub(crate) use observation::{
    PhysicalResidencyAllocationBoundaryEvent, PhysicalResidencyAllocationBoundaryKind,
    PhysicalResidencyAllocationTrace,
};
pub(crate) use observation::{
    PhysicalResidencyAllocationEventCounters, PhysicalResidencyAllocationEventObserver,
    PhysicalResidencyAllocationEventSnapshot, PhysicalResidencyCounters, PhysicalResidencyShutdown,
};
pub(crate) use operation_allocation::{
    ForegroundWriteAllocationGrant, MaintenanceAllocationGrant, OperationAllocationGrant,
};
#[cfg(feature = "certification-test-authority")]
pub use pool::{
    certification_set_m10_skip_inflight_check, certification_set_m10_skip_stale_gen_check,
    certification_set_m9_skip_barrier_incomplete,
};
pub use pool::{FrameStaging, PhysicalFrameKey};
pub(crate) use pool::{PhysicalCandidateFrameKey, PhysicalResidencyIncarnation};
pub use pool_ownership::{
    CandidateFrameCleanAuthority, FrameStagingOwner, FrameWritebackCleanAuthority,
};
pub(in crate::physical_runtime::cache::staging) use pressure::PhysicalResidencyPressureDemand;
pub(crate) use pressure::{
    PhysicalResidencyLimitsBuilder, PhysicalResidencyPressureDenial, ResidencyLimitAuthority,
};
pub use retirement::PhysicalResidencyRetirementDenial;
pub(crate) use retirement::{RetiredOperationAllocation, RetiredPhysicalFrame};
pub use work_kind::PhysicalSpeculativeWorkKind;
pub use writeback_fence::{ArenaReuseBarrier, WritebackFenceDrainDenial};
pub(crate) use writeback_range_posture::PhysicalWritebackRangePosture;
