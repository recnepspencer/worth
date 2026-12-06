/// Why a Store instance could not install its physical-work runtime. Each
/// refusal happens before any owner is installed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PhysicalWorkRuntimeConstructionFailure {
    ProfileRejected(crate::physical_runtime::PhysicalWorkProfileDenial),
    SchedulerCapabilityRejected(worth_store_io_scheduler::IoSchedulerBackendCapabilityDenial),
    DurabilityStateReopenRejected(super::PhysicalDurabilityStateReopenFailure),
    /// Serving could not reserve the capture envelope of the released-drop
    /// custody it would hold.
    ServingCaptureCustodyReservationRejected(
        crate::physical_runtime::ReleaseCertificateCapacityDenial,
    ),
}
