pub(in crate::physical_runtime) mod artifact_tree;
pub(super) mod candidate_frame_publishers;
pub(super) mod candidate_frame_residency;
mod capability;
mod carried_inline_page_slot;
mod carried_manifest_slot;
#[cfg(feature = "certification-test-authority")]
mod certification;
mod dirty;
#[cfg(not(feature = "certification-test-authority"))]
pub(in crate::physical_runtime::record_serving) use dirty::{
    AdmittedDirtyFrame, PhysicalWritebackExecution,
};
mod failure;
pub(super) mod frame_load_failure;
pub(super) mod frame_loading;
pub(super) mod frame_ports;
pub(in crate::physical_runtime) use frame_ports::RecordFramePorts;
mod frame_read_failure;
pub(super) mod frame_work_trace;
pub(super) mod initialization_artifacts;
mod pressure_evidence;
pub(super) mod publication_artifacts;
pub(super) mod record_frame_reader;
mod residency_observation;
pub(in crate::physical_runtime) mod scheduled_writeback;
mod scoped_allocation;
pub(super) mod serving_artifacts;
mod speculation;

pub(super) use capability::PhysicalResidencyWorkPort;
#[cfg(feature = "certification-test-authority")]
pub use certification::{
    AdmittedDirtyFrame, AdmittedPhysicalWriteback, CertificationFrameFaultCause,
    CertificationFrameReadFailure, CertificationFrameWorkFailure, CertificationResidentFrame,
    CertificationScopeAdmissionFailure, CertificationScopePressure, CertificationScopedAllocation,
    PhysicalDirtyTransitionFailure, PhysicalResidencyCertification, PhysicalWritebackExecution,
    PhysicalWritebackInspectionRequired, PhysicalWritebackSettlement,
    PhysicalWritebackTransitionFailure, PreparedPhysicalWriteback, ReadyPhysicalWriteback,
    RetryablePhysicalWriteback,
};
pub(super) use dirty::FrameWritebackPort;
pub use dirty::{
    PhysicalRecordWritebackFailureCause, PhysicalRecordWritebackFailureEvidence,
    PhysicalWritebackFailureCause,
};
pub use failure::{
    PhysicalRecordResidencyFailure, PhysicalRecordResidencyFailureKind,
    PhysicalRecordResidencyFailureReason,
};
pub use frame_read_failure::{
    PhysicalFrameFaultCause, PhysicalFrameReadFailure, PhysicalFrameWorkFailure,
};
pub use pressure_evidence::{
    PhysicalRecordPressureBasis, PhysicalRecordPressureEvidence, PhysicalResidencyRetryPosture,
};
#[cfg(feature = "certification-test-authority")]
pub use residency_observation::{
    PhysicalResidencyAllocationBoundaryEvent, PhysicalResidencyAllocationBoundaryKind,
    PhysicalResidencyAllocationTrace,
};
pub use residency_observation::{
    PhysicalResidencyAllocationEventSnapshot, PhysicalResidencyAllocationSnapshot,
    PhysicalResidencyCounterSnapshot, PhysicalResidencyObservation,
    PhysicalWritebackCounterSnapshot,
};
pub(in crate::physical_runtime) use scoped_allocation::MaintenanceRetainedDirectoryCharge;
pub use scoped_allocation::{
    BlobPhysicalAllocation, LayoutPhysicalAllocation, MaintenancePhysicalAllocation,
    PhysicalScopedAllocationAdmission, PhysicalScopedAllocationFailure, RecoveryPhysicalAllocation,
    ScrubPhysicalAllocation, VerificationPhysicalAllocation,
};
pub use speculation::{
    PhysicalPrefetchIntent, PhysicalPrefetchOutcome, PhysicalReadAheadBatch,
    PhysicalReadAheadFrameOutcome, PhysicalReadAheadIntent, PhysicalReadAheadIntentDenial,
    PhysicalReadAheadOutcome, PhysicalSpeculativeReadDrop, PhysicalSpeculativeReadFailure,
};
