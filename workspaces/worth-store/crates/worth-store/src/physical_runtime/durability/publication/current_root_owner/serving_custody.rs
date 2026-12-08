//! Serving entry funds the standing capture reservation of a selected ledger
//! that holds released-drop custody, before Serving is sealed, so a pool hold
//! taken after entry cannot starve the checkpoints that certify it. An unfundable
//! reservation denies entry before any effect. A ledger with no custody holds
//! no bytes; its first drop admission establishes the reservation before the
//! drop's effects.

use super::release_capacity::{
    backing::ReleasePublicationAllocationOwner, ReleaseCertificateCapacityDenial,
    ReleaseLedgerState,
};
use super::CheckpointCustodyOrigin;

pub(in crate::physical_runtime) struct ServingCheckpointCustody {
    pub(super) origin: CheckpointCustodyOrigin,
    pub(super) release_allocation: ReleasePublicationAllocationOwner,
    pub(super) release_ledger: ReleaseLedgerState,
}

impl ServingCheckpointCustody {
    /// Reserves the selected ledger's capture envelope when it holds released-drop custody.
    pub(in crate::physical_runtime) fn reserve(
        origin: CheckpointCustodyOrigin,
        frame_ports: crate::physical_runtime::record_serving::RecordFramePorts,
        ceiling: crate::physical_runtime::PhysicalRecoveryAllocationAdmission,
        runtime: crate::physical_runtime::RuntimeIdentity,
        generation: crate::physical_runtime::LifecycleGeneration,
        lifecycle: std::sync::Arc<crate::physical_runtime::lifecycle::LifecycleState>,
        capture_scan_bytes: u64,
    ) -> Result<Self, ReleaseCertificateCapacityDenial> {
        let release_allocation = ReleasePublicationAllocationOwner::new(
            frame_ports,
            ceiling,
            runtime,
            generation,
            lifecycle,
            capture_scan_bytes,
        );
        let mut release_ledger = ReleaseLedgerState::from_origin(origin);
        if let Some(ledger) = release_ledger
            .selected_mut()
            .filter(|ledger| ledger.holds_release_custody())
        {
            ledger.reserve_capture_custody(&release_allocation, ceiling, None)?;
        }
        Ok(Self {
            origin,
            release_allocation,
            release_ledger,
        })
    }
}
