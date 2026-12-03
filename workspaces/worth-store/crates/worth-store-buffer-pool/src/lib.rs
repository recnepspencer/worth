#![doc = include_str!("physical_residency/compile_fail_proofs.md")]
#![forbid(unsafe_code)]

mod allocation_generation_guard;
mod physical_residency;
#[cfg(any(test, feature = "certification-test-authority"))]
pub use physical_residency::{
    certification_set_m10_skip_inflight_check, certification_set_m10_skip_stale_gen_check,
    certification_set_m9_skip_barrier_incomplete,
};
pub use physical_residency::{
    ArenaReuseBarrier, BufferPoolQueueDeclarationContext, BufferPoolQueueGroupingScope,
    BufferPoolQueueWriteDurability, BufferPoolReadQueueExecutionDeclaration,
    BufferPoolReadQueueExecutionKind, BufferPoolWritebackQueueExecutionDeclaration,
    CandidateFrameCleanAuthority, CleanFrameIntegrityValidationDenial, DirtyPhysicalFrame,
    ForegroundReadAllocationGrant, ForegroundWriteAllocationGrant, FrameWritebackCleanAuthority,
    MaintenanceAllocationGrant, OperationAllocationGrant, OperationAllocationObservation,
    PhysicalBoundedFrameAccess, PhysicalBoundedFrameFaultOwner, PhysicalBoundedFrameFaultWaiter,
    PhysicalBoundedFrameKey, PhysicalCandidateBatchAdmission, PhysicalCandidateBatchReservation,
    PhysicalCandidateFrameKey, PhysicalCandidateFrameReservation, PhysicalDirtyFrameBasis,
    PhysicalDirtyGeneration, PhysicalDirtyGenerationCaptureCompletion,
    PhysicalDirtyGenerationCaptureSession, PhysicalDirtyGenerationCaptureStep,
    PhysicalDirtyGenerationSlice, PhysicalDirtyReplacementError,
    PhysicalDirtyReplacementReservation, PhysicalFrameAccess, PhysicalFrameFaultError,
    PhysicalFrameFaultOwner, PhysicalFrameFaultWaiter, PhysicalFrameKey, PhysicalFrameLease,
    PhysicalFrameLoadTerminal, PhysicalFrameLoadTerminalKind, PhysicalFrameLoadingIdentity,
    PhysicalOperationAllocationScope, PhysicalResidencyAllocationBoundaryEvent,
    PhysicalResidencyAllocationBoundaryKind, PhysicalResidencyAllocationEventCounters,
    PhysicalResidencyAllocationEventObserver, PhysicalResidencyAllocationEventSnapshot,
    PhysicalResidencyAllocationOperation, PhysicalResidencyAllocationTrace,
    PhysicalResidencyCounters, PhysicalResidencyDenial, PhysicalResidencyDimension,
    PhysicalResidencyIncarnation, PhysicalResidencyLimits, PhysicalResidencyLimitsAdmissionDenial,
    PhysicalResidencyLimitsBuilder, PhysicalResidencyPool, PhysicalResidencyPoolOwner,
    PhysicalResidencyPressureDenial, PhysicalResidencyShutdown, PhysicalResidentFrameGeneration,
    PhysicalSpeculativeWorkKind, PhysicalWritebackClaim, PhysicalWritebackRangePosture,
    PrefetchResidencyGrant, ReadAheadFrameGrant, ReadAheadResidencyGrant, ResidencyLimitAuthority,
    WriteBehindResidencyGrant, WritebackFenceDrainDenial,
};
pub use physical_residency::{
    PhysicalResidencyRetirementDenial, RetiredOperationAllocation, RetiredPhysicalFrame,
};
