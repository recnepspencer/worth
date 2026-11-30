use super::{
    FrontierPinPage, HomeRootManifest, LeaseState, LeaseTransition, PinId, PinSpec,
    PinnedFrontierLease, RetentionPortDenial, RuntimeWorldRetentionPort,
};
use worth_execution::{ExecutionRequest, WorkCeilingDenial};

/// Request admission for the physical retention owner installed on a World.
/// The physical owner retains custody and arbitrates reclamation.
pub struct RuntimeWorldFrontierRetention<'home> {
    physical: &'home dyn RuntimeWorldRetentionPort,
}

impl<'home> RuntimeWorldFrontierRetention<'home> {
    /// Lend the request-checking door over the composing Home's physical owner.
    pub fn new(physical: &'home dyn RuntimeWorldRetentionPort) -> Self {
        Self { physical }
    }

    pub fn capture_and_pin_frontier(
        &self,
        request: &ExecutionRequest<'_, '_>,
        spec: PinSpec,
    ) -> Result<PinnedFrontierLease, RetentionPortDenial> {
        admit(request, 1)?;
        self.physical.capture_and_pin_frontier(spec)
    }

    pub fn expire_lease(
        &self,
        request: &ExecutionRequest<'_, '_>,
        pin: PinId,
    ) -> Result<LeaseTransition, RetentionPortDenial> {
        admit(request, 1)?;
        self.physical.expire_lease(pin)
    }

    pub fn lease_state(
        &self,
        request: &ExecutionRequest<'_, '_>,
        pin: PinId,
    ) -> Result<Option<LeaseState>, RetentionPortDenial> {
        admit(request, 1)?;
        Ok(self.physical.lease_state(pin))
    }

    pub fn pinned_manifest(
        &self,
        request: &ExecutionRequest<'_, '_>,
        pin: PinId,
    ) -> Result<HomeRootManifest, RetentionPortDenial> {
        admit(request, 1)?;
        self.physical.pinned_manifest(pin)
    }

    pub fn read_pinned_manifest(
        &self,
        request: &ExecutionRequest<'_, '_>,
        pin: PinId,
    ) -> Result<HomeRootManifest, RetentionPortDenial> {
        admit(request, 1)?;
        self.physical.read_pinned_manifest(pin)
    }

    pub fn live_pins_after(
        &self,
        request: &ExecutionRequest<'_, '_>,
        after: Option<PinId>,
        maximum: std::num::NonZeroUsize,
    ) -> Result<FrontierPinPage, RetentionPortDenial> {
        admit(request, maximum.get() as u64)?;
        self.physical.live_pins_after(after, maximum)
    }

    /// Where the World's occurrence journal stood at each live pin.
    pub(crate) fn pinned_world_positions(
        &self,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<std::collections::BTreeSet<u64>, RetentionPortDenial> {
        const PAGE: std::num::NonZeroUsize = std::num::NonZeroUsize::new(64).unwrap();
        let mut positions = std::collections::BTreeSet::new();
        let mut after = None;
        loop {
            let page = self.live_pins_after(request, after, PAGE)?;
            for &pin in page.pins() {
                match self.pinned_manifest(request, pin) {
                    Ok(manifest) => positions.insert(manifest.world_root().position()),
                    // The pin drained since its page was read.
                    Err(RetentionPortDenial::PinNotFound) => false,
                    Err(denial) => return Err(denial),
                };
            }
            match page.next_after() {
                Some(next) => after = Some(next),
                None => return Ok(positions),
            }
        }
    }

    pub fn settle_drained(
        &self,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<usize, RetentionPortDenial> {
        admit(request, 1)?;
        self.physical.settle_drained()
    }
}

/// Fund the World-side dispatch before handing off to the physical policy.
fn admit(request: &ExecutionRequest<'_, '_>, units: u64) -> Result<(), RetentionPortDenial> {
    let (checked, _) = request
        .run_native_with_checkpoint(|context| {
            if context.has_accounting() {
                context.checkpoint(units)
            } else {
                context.poll()
            }
        })
        .map_err(RetentionPortDenial::RequestStopped)?;
    checked
        .map_err(WorkCeilingDenial::Stopped)
        .map_err(RetentionPortDenial::RequestStopped)
}
