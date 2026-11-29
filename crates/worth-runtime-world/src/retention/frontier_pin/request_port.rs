use super::{
    HomeRootManifest, LeaseState, LeaseTransition, PinId, PinSpec, PinnedFrontierLease,
    RetentionPortDenial, RuntimeWorldRetentionPort,
};
use worth_execution::{ExecutionRequest, WorkCeilingDenial};

/// Request admission for the physical retention owner installed on a World.
/// The physical owner retains custody and arbitrates reclamation.
pub struct RuntimeWorldFrontierRetention<'home> {
    physical: &'home dyn RuntimeWorldRetentionPort,
}

impl<'home> RuntimeWorldFrontierRetention<'home> {
    pub(crate) fn new(physical: &'home dyn RuntimeWorldRetentionPort) -> Self {
        Self { physical }
    }

    pub fn capture_and_pin_frontier(
        &self,
        request: &ExecutionRequest<'_, '_>,
        spec: PinSpec,
    ) -> Result<PinnedFrontierLease, RetentionPortDenial> {
        admit(request)?;
        self.physical.capture_and_pin_frontier(spec)
    }

    pub fn expire_lease(
        &self,
        request: &ExecutionRequest<'_, '_>,
        pin: PinId,
    ) -> Result<LeaseTransition, RetentionPortDenial> {
        admit(request)?;
        self.physical.expire_lease(pin)
    }

    pub fn lease_state(
        &self,
        request: &ExecutionRequest<'_, '_>,
        pin: PinId,
    ) -> Result<Option<LeaseState>, RetentionPortDenial> {
        admit(request)?;
        Ok(self.physical.lease_state(pin))
    }

    pub fn pinned_manifest(
        &self,
        request: &ExecutionRequest<'_, '_>,
        pin: PinId,
    ) -> Result<HomeRootManifest, RetentionPortDenial> {
        admit(request)?;
        self.physical.pinned_manifest(pin)
    }

    pub fn settle_drained(
        &self,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<usize, RetentionPortDenial> {
        admit(request)?;
        self.physical.settle_drained()
    }
}

/// Fund the World-side dispatch before handing off to the physical policy.
fn admit(request: &ExecutionRequest<'_, '_>) -> Result<(), RetentionPortDenial> {
    let (checked, _) = request
        .run_native_with_checkpoint(|context| {
            if context.has_accounting() {
                context.checkpoint(1)
            } else {
                context.poll()
            }
        })
        .map_err(RetentionPortDenial::RequestStopped)?;
    checked
        .map_err(WorkCeilingDenial::Stopped)
        .map_err(RetentionPortDenial::RequestStopped)
}
