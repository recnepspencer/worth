//! Frontier pin custody through the selected Home's installed retention owner.

use std::num::NonZeroUsize;
use worth_execution::ExecutionRequest;
use worth_runtime_world::facade::{RetentionPortDenial, RuntimeWorldFrontierRetention};
use worth_store_application::facade::{ApplicationFrontierRetentionDenial, DurableHomeRetention};

pub use worth_runtime_world::facade::{
    FrontierPinPage, HomeRootManifest, LeaseState, LeaseTransition, NestedDropPolicy, PinId,
    PinScope, PinSpec,
};

/// Pin identities stay with their Home until explicitly expired. The Directory
/// owner persists them before returning custody to the caller.
pub struct HomeFrontierPins<'home>(PinOwner<'home>);

enum PinOwner<'home> {
    Memory(RuntimeWorldFrontierRetention<'home>),
    Directory(DurableHomeRetention),
}

impl<'home> HomeFrontierPins<'home> {
    pub(super) fn directory(retention: DurableHomeRetention) -> Self {
        Self(PinOwner::Directory(retention))
    }

    pub(super) fn memory(retention: RuntimeWorldFrontierRetention<'home>) -> Self {
        Self(PinOwner::Memory(retention))
    }

    pub fn pin(
        &self,
        request: &ExecutionRequest<'_, '_>,
        spec: PinSpec,
    ) -> Result<(PinId, HomeRootManifest), ApplicationFrontierRetentionDenial> {
        match &self.0 {
            PinOwner::Directory(owner) => owner.capture_and_pin_frontier_in(request, spec),
            PinOwner::Memory(owner) => owner
                .capture_and_pin_frontier(request, spec)
                .map(|lease| lease.into_catalog_pin())
                .map_err(ApplicationFrontierRetentionDenial::Unavailable),
        }
    }

    pub fn expire(
        &self,
        request: &ExecutionRequest<'_, '_>,
        pin: PinId,
    ) -> Result<LeaseTransition, ApplicationFrontierRetentionDenial> {
        match &self.0 {
            PinOwner::Directory(owner) => owner.expire_lease_in(request, pin),
            PinOwner::Memory(owner) => owner
                .expire_lease(request, pin)
                .map_err(ApplicationFrontierRetentionDenial::Unavailable),
        }
    }

    /// Read the sealed manifest through a fresh loan. An expiring pin fences
    /// new readers even while its roots remain protected by a child.
    pub fn read(
        &self,
        request: &ExecutionRequest<'_, '_>,
        pin: PinId,
    ) -> Result<HomeRootManifest, RetentionPortDenial> {
        match &self.0 {
            PinOwner::Directory(owner) => {
                RuntimeWorldFrontierRetention::new(owner).read_pinned_manifest(request, pin)
            }
            PinOwner::Memory(owner) => owner.read_pinned_manifest(request, pin),
        }
    }

    /// List pins still protecting roots, ordered by pin identity. Continue
    /// using the page's continuation. Each page observes the live table.
    pub fn list(
        &self,
        request: &ExecutionRequest<'_, '_>,
        after: Option<PinId>,
        maximum: NonZeroUsize,
    ) -> Result<FrontierPinPage, RetentionPortDenial> {
        match &self.0 {
            PinOwner::Directory(owner) => {
                RuntimeWorldFrontierRetention::new(owner).live_pins_after(request, after, maximum)
            }
            PinOwner::Memory(owner) => owner.live_pins_after(request, after, maximum),
        }
    }
}
