use super::super::ArenaCompactionOwner;
use crate::physical_runtime::durability::PhysicalMutationUnresolvedBindingObservation;
use crate::physical_runtime::record_serving::arena::ArenaReservationObligation;
use crate::physical_runtime::record_serving::arena::{
    ArenaAllocationDenial, SharedArenaAllocationOwner,
};
use crate::physical_runtime::stability::PhysicalRootReadLease;
use crate::physical_runtime::PreparedPhysicalMutation;
use std::sync::{Arc, Mutex};
use worth_store_physical_format::PhysicalExtentCopyIntent;
use worth_store_physical_format::{ExtentArenaRange, PhysicalExtentCopyResolutionKind};

/// Director ownership survives every transient prepared/adopted copy carrier.
pub(in super::super::super) type SharedCopyObligation = Arc<Mutex<CopyObligation>>;

pub(super) enum CopyBinding {
    Live(PhysicalMutationUnresolvedBindingObservation),
    /// No final publication WAL binding exists. Reopen may abandon this copy
    /// obligation, but cannot invent the original unsealed admission.
    RecoveredUnpublished,
}

pub(in super::super::super) struct CopyObligation {
    pub(super) operation: [u8; 32],
    pub(super) source_lease: PhysicalRootReadLease,
    pub(super) reservation: SharedCopyDestination,
    // Physical candidate space is not WAL metadata. It transfers to the
    // displaced source at publication, or remains until durable cancellation.
    pub(super) physical_growth: Option<crate::physical_runtime::durability::RetainedByteLease>,
    pub(super) binding: CopyBinding,
    pub(super) intent: Option<(PhysicalExtentCopyIntent, u64, [u8; 32])>,
    pub(super) carrier_alive: bool,
    pub(super) publication_lsn: Option<u64>,
    pub(super) resolved: bool,
    pub(super) published_root: Option<u64>,
    pub(super) resolution: Option<CopyResolution>,
    pub(super) inspection: bool,
    pub(super) drained: bool,
    pub(super) resolution_requested:
        Option<worth_store_physical_format::PhysicalExtentCopyResolutionKind>,
}

/// Dropping this carrier does not drop the director's obligation. It merely
/// makes durable cancellation possible when no final publication has escaped.
pub(super) struct CopyCapabilityHold {
    obligation: SharedCopyObligation,
}

impl CopyCapabilityHold {
    pub(super) fn issue(obligation: &SharedCopyObligation) -> Result<Self, ()> {
        let mut state = obligation.lock().unwrap_or_else(|e| e.into_inner());
        if state.carrier_alive
            || state.resolved
            || state.resolution_requested.is_some()
            || state.inspection
        {
            return Err(());
        }
        state.carrier_alive = true;
        Ok(Self {
            obligation: Arc::clone(obligation),
        })
    }
    pub(super) fn bind_publication(&self, lsn: u64) -> Result<(), ()> {
        let mut state = self.obligation.lock().unwrap_or_else(|e| e.into_inner());
        let (_, intent_lsn, _) = state.intent.ok_or(())?;
        if state.resolved
            || state.resolution_requested.is_some()
            || state.inspection
            || !state.carrier_alive
            || lsn <= intent_lsn
            || state.publication_lsn.is_some_and(|prior| prior != lsn)
        {
            return Err(());
        }
        state.publication_lsn = Some(lsn);
        Ok(())
    }
    pub(super) fn require_live(&self) -> Result<(), ()> {
        let state = self.obligation.lock().unwrap_or_else(|e| e.into_inner());
        if state.resolved
            || !state.carrier_alive
            || state.resolution_requested.is_some()
            || state.inspection
        {
            return Err(());
        }
        state.source_lease.require_live().map_err(|_| ())
    }
    pub(super) fn release_publication_before_effect(&self, lsn: u64) -> Result<(), ()> {
        let mut state = self.obligation.lock().unwrap_or_else(|e| e.into_inner());
        if state.publication_lsn != Some(lsn)
            || state.published_root.is_some()
            || state.resolved
            || state.resolution_requested.is_some()
            || state.inspection
        {
            return Err(());
        }
        state.publication_lsn = None;
        Ok(())
    }
}
impl Drop for CopyCapabilityHold {
    fn drop(&mut self) {
        self.obligation
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .carrier_alive = false;
    }
}

pub(in super::super::super) type SharedCopyDestination = Arc<Mutex<CopyDestination>>;

pub(in super::super::super) enum CopyDestination {
    Reserved(ArenaReservationObligation),
    /// Installed before serving; the first allocator reconstruction subtracts
    /// this exact range before returning the allocator to any caller.
    Deferred(ExtentArenaRange),
    PendingPublication,
    Published,
    Released,
}

impl CopyDestination {
    pub(in super::super::super) fn restore(
        &mut self,
        owner: &SharedArenaAllocationOwner,
    ) -> Result<(), ArenaAllocationDenial> {
        if let Self::Deferred(range) = self {
            *self = Self::Reserved(ArenaReservationObligation::restore(owner, *range)?);
        }
        Ok(())
    }
    pub(super) fn cancel_after_resolution(&mut self) -> Result<(), ()> {
        match self {
            Self::Reserved(claim) => claim.cancel_after_resolution()?,
            Self::Deferred(_) => {}
            Self::PendingPublication | Self::Published | Self::Released => return Err(()),
        }
        *self = Self::Released;
        Ok(())
    }
}

/// Persisted verified evidence is deliberately distinct from a live I/O
/// receipt. Neither variant permits forging fresh durability work.
pub(super) enum CopyResolution {
    Live(
        PhysicalExtentCopyResolutionKind,
        crate::physical_runtime::durability::DurableMaintenanceReceipt,
    ),
    Recovered {
        kind: PhysicalExtentCopyResolutionKind,
        end_lsn: u64,
    },
}
impl CopyResolution {
    pub(super) fn kind(&self) -> PhysicalExtentCopyResolutionKind {
        match self {
            Self::Live(kind, _) | Self::Recovered { kind, .. } => *kind,
        }
    }
    pub(super) fn end_lsn(&self) -> u64 {
        match self {
            Self::Live(_, receipt) => receipt.interval().3,
            Self::Recovered { end_lsn, .. } => *end_lsn,
        }
    }
    pub(super) fn start_lsn(&self) -> u64 {
        match self {
            Self::Live(_, receipt) => receipt.interval().2,
            Self::Recovered { end_lsn, .. } => end_lsn - 1,
        }
    }
}

/// Captured before the prepared carrier moves. Keeping this exact ledger alive
/// also covers a concurrent cancellation that removes the director's slot.
pub(in super::super::super) struct CopyFailureObligation {
    obligation: SharedCopyObligation,
}

impl ArenaCompactionOwner {
    pub(in super::super::super) fn copy_failure_obligation(
        &self,
        prepared: &PreparedPhysicalMutation,
    ) -> Option<CopyFailureObligation> {
        let source = prepared.extent_copy_source()?;
        let slot = self.lock_copy_obligation();
        let obligation = slot.as_ref()?;
        let state = obligation.lock().unwrap_or_else(|e| e.into_inner());
        if state.operation != prepared.idempotency_identity().bytes()
            || state.intent.map(|(intent, _, _)| intent.source()) != Some(source)
        {
            return None;
        }
        Some(CopyFailureObligation {
            obligation: Arc::clone(obligation),
        })
    }
    /// Called after the normal rewrite guard has installed displaced-source
    /// retention. The live destination is no longer excess candidate space.
    pub(in super::super::super) fn release_copy_candidate_after_source_retained(&self) {
        let slot = self.lock_copy_obligation();
        let Some(obligation) = slot.as_ref() else {
            return;
        };
        let mut state = obligation.lock().unwrap_or_else(|e| e.into_inner());
        if state.published_root.is_some() {
            drop(state.physical_growth.take());
        }
    }
}

impl CopyFailureObligation {
    /// The final publication has not escaped and no transient carrier can
    /// resume it. Any earlier copy effects remain owned by this independent
    /// ledger (or its completed cancellation), not by an exclusive root fence.
    pub(in super::super::super) fn permits_root_release(&self) -> bool {
        let state = self.obligation.lock().unwrap_or_else(|e| e.into_inner());
        state.publication_lsn.is_none()
            && state.published_root.is_none()
            && !state.inspection
            && !state.carrier_alive
    }
}
#[cfg(test)]
mod tests {
    use super::CopyDestination;
    use worth_store_physical_format::{ExtentArenaId, ExtentArenaRange};

    #[test]
    fn deferred_destination_is_released_once_and_published_destinations_cannot_cancel() {
        let range = ExtentArenaRange::new(ExtentArenaId::new(1).unwrap(), 0, 4096).unwrap();
        let mut deferred = CopyDestination::Deferred(range);
        assert!(deferred.cancel_after_resolution().is_ok());
        assert!(deferred.cancel_after_resolution().is_err());

        let mut published = CopyDestination::Published;
        assert!(published.cancel_after_resolution().is_err());
        assert!(matches!(published, CopyDestination::Published));
    }
}
