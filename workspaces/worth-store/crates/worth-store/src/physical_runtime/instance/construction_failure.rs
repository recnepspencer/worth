/// Why a Store instance could not install its physical-work runtime. Each
/// refusal happens before any owner is installed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PhysicalWorkRuntimeConstructionFailure {
    DurableWorkRequiresInspection(crate::physical_runtime::RecoveryWorkReason),
    ProfileRejected(crate::physical_runtime::PhysicalWorkProfileDenial),
    BackendCapabilityRejected(worth_store_physical_backend::BackendCapabilityAdmissionDenial),
    DurabilityStateReopenRejected(super::PhysicalDurabilityStateReopenFailure),
    /// Serving could not reserve the capture envelope of the released-drop
    /// custody it would hold.
    ServingCaptureCustodyReservationRejected(
        crate::physical_runtime::ReleaseCertificateCapacityDenial,
    ),
}
