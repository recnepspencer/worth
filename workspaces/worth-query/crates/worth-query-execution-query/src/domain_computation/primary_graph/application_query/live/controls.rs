use std::num::NonZeroUsize;
use std::sync::Arc;

use worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope;

use worth_runtime_bridge::facade::{
    BackpressurePosture, BridgeLiveResumeBasis, BridgeLiveSubscriptionOptions,
    BridgeLiveSubscriptionWake, DeliveryCoalescing,
};
use worth_signal::facade::ObservationPolicy;

/// Why live-read controls could not be built from the given bounds.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryApplicationLiveControlDenial {
    /// The delivery buffer or requested batch capacity was zero.
    ZeroBufferCapacity,
    /// The materialized record limit was zero.
    ZeroMaterializedRecordLimit,
}

/// Request scope, channel backpressure and materialized result cardinality.
#[derive(Clone)]
pub struct WorthQueryApplicationLiveControls {
    request: WorthQueryRequestScope,
    buffer_capacity: NonZeroUsize,
    maximum_materialized_record_count: NonZeroUsize,
    options: BridgeLiveSubscriptionOptions,
    wake: Option<Arc<BridgeLiveSubscriptionWake>>,
    observation: ObservationPolicy,
}

impl WorthQueryApplicationLiveControls {
    pub fn bounded(
        request: WorthQueryRequestScope,
        buffer_capacity: usize,
        maximum_materialized_record_count: usize,
    ) -> Result<Self, WorthQueryApplicationLiveControlDenial> {
        let buffer_capacity = NonZeroUsize::new(buffer_capacity)
            .ok_or(WorthQueryApplicationLiveControlDenial::ZeroBufferCapacity)?;
        let maximum_materialized_record_count =
            NonZeroUsize::new(maximum_materialized_record_count)
                .ok_or(WorthQueryApplicationLiveControlDenial::ZeroMaterializedRecordLimit)?;
        Ok(Self {
            request,
            buffer_capacity,
            maximum_materialized_record_count,
            options: BridgeLiveSubscriptionOptions {
                coalescing: DeliveryCoalescing::BoundedBatch(buffer_capacity.get()),
                backpressure: BackpressurePosture::DropOldest,
            },
            wake: None,
            observation: ObservationPolicy::default(),
        })
    }

    pub const fn request(&self) -> &WorthQueryRequestScope {
        &self.request
    }

    pub const fn buffer_capacity(&self) -> usize {
        self.buffer_capacity.get()
    }

    pub const fn maximum_materialized_record_count(&self) -> NonZeroUsize {
        self.maximum_materialized_record_count
    }

    pub fn with_delivery(
        mut self,
        coalescing: DeliveryCoalescing,
        backpressure: BackpressurePosture,
    ) -> Result<Self, WorthQueryApplicationLiveControlDenial> {
        if coalescing == DeliveryCoalescing::BoundedBatch(0) {
            return Err(WorthQueryApplicationLiveControlDenial::ZeroBufferCapacity);
        }
        self.options = BridgeLiveSubscriptionOptions {
            coalescing,
            backpressure,
        };
        Ok(self)
    }

    pub fn with_wake(mut self, wake: Arc<BridgeLiveSubscriptionWake>) -> Self {
        self.wake = Some(wake);
        self
    }

    /// Selects which commits a whole-result subscription delivers. Record
    /// streams deliver their declared effects and ignore it.
    pub fn with_observation(mut self, observation: ObservationPolicy) -> Self {
        self.observation = observation;
        self
    }

    pub const fn observation(&self) -> ObservationPolicy {
        self.observation
    }

    pub const fn delivery_options(&self) -> BridgeLiveSubscriptionOptions {
        self.options
    }

    pub fn wake(&self) -> Option<&Arc<BridgeLiveSubscriptionWake>> {
        self.wake.as_ref()
    }

    pub(crate) fn replace_request(&mut self, request: WorthQueryRequestScope) {
        self.request = request;
    }
}
#[cfg(test)]
#[path = "controls_inline_type_budget.rs"]
pub(crate) mod inline_type_budget;

worth_query_admission::query_denial_report!(
    WorthQueryApplicationLiveControlDenial, "query.live.controls", "Live subscription controls are invalid.",
    match {
        Self::ZeroBufferCapacity | Self::ZeroMaterializedRecordLimit => (InvalidInput),
    }
);
