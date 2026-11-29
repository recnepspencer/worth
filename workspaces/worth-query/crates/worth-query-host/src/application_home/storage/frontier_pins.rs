//! The Directory frontier pin owner admits each mutation under a funded request.

use worth_execution::ExecutionRequest;
use worth_store_application::facade::{ApplicationFrontierRetentionDenial, DurableHomeRetention};

pub use worth_runtime_world::facade::{
    HomeRootManifest, LeaseState, LeaseTransition, NestedDropPolicy, PinId, PinScope, PinSpec,
};

/// Store-issued pin custody. The pin identity survives reopening and expiry
/// is an explicit funded operation.
pub struct HomeFrontierPins(DurableHomeRetention);

impl HomeFrontierPins {
    pub(super) fn new(retention: DurableHomeRetention) -> Self {
        Self(retention)
    }

    pub fn pin(
        &self,
        request: &ExecutionRequest<'_, '_>,
        spec: PinSpec,
    ) -> Result<(PinId, HomeRootManifest), ApplicationFrontierRetentionDenial> {
        self.0.capture_and_pin_frontier_in(request, spec)
    }

    pub fn expire(
        &self,
        request: &ExecutionRequest<'_, '_>,
        pin: PinId,
    ) -> Result<LeaseTransition, ApplicationFrontierRetentionDenial> {
        self.0.expire_lease_in(request, pin)
    }
}
