//! How much a live subscription buffers, reads and delivers.
use std::sync::Arc;

use worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope;
use worth_query_execution::facade::primary_graph::{
    BackpressurePosture, BridgeLiveSubscriptionOptions, BridgeLiveSubscriptionWake,
    DeliveryCoalescing, ObservationPolicy, WorthQueryApplicationLiveControls,
};

use super::WorthQueryApplicationLiveOpenRequestDenial;

/// Bounds for a live query subscription: its buffer capacity, maximum results and maximum
/// optional work. `None` imposes no work ceiling. Build with `bounded`.
pub struct WorthQueryApplicationLiveLimits {
    buffer_capacity: usize,
    pub(in crate::application_entry) maximum_results: usize,
    delivery: BridgeLiveSubscriptionOptions,
    wake: Option<Arc<BridgeLiveSubscriptionWake>>,
    observation: Option<ObservationPolicy>,
}

impl WorthQueryApplicationLiveLimits {
    pub const fn bounded(buffer_capacity: usize, maximum_results: usize) -> Self {
        Self {
            buffer_capacity,
            maximum_results,
            delivery: BridgeLiveSubscriptionOptions {
                coalescing: DeliveryCoalescing::BoundedBatch(buffer_capacity),
                backpressure: BackpressurePosture::DropOldest,
            },
            wake: None,
            observation: None,
        }
    }

    pub fn with_delivery(
        mut self,
        coalescing: DeliveryCoalescing,
        backpressure: BackpressurePosture,
    ) -> Self {
        self.delivery = BridgeLiveSubscriptionOptions {
            coalescing,
            backpressure,
        };
        self
    }

    pub fn with_wake(mut self, wake: Arc<BridgeLiveSubscriptionWake>) -> Self {
        self.wake = Some(wake);
        self
    }

    /// Selects which commits a whole-result subscription delivers, by default
    /// only those that change an observed fact.
    pub const fn with_observation(mut self, observation: ObservationPolicy) -> Self {
        self.observation = Some(observation);
        self
    }

    pub fn from_controls(controls: &WorthQueryApplicationLiveControls) -> Self {
        Self {
            buffer_capacity: controls.buffer_capacity(),
            maximum_results: controls.maximum_materialized_record_count().get(),
            delivery: controls.delivery_options(),
            wake: controls.wake().cloned(),
            observation: Some(controls.observation()),
        }
    }

    pub(in crate::application_entry) fn controls(
        &self,
        request: &WorthQueryRequestScope,
    ) -> Result<WorthQueryApplicationLiveControls, WorthQueryApplicationLiveOpenRequestDenial> {
        let controls = WorthQueryApplicationLiveControls::bounded(
            request.clone(),
            self.buffer_capacity,
            self.maximum_results,
        )
        .and_then(|controls| {
            controls.with_delivery(self.delivery.coalescing, self.delivery.backpressure)
        })
        .map_err(WorthQueryApplicationLiveOpenRequestDenial::Controls)?
        .with_observation(self.observation.unwrap_or_default());
        Ok(match &self.wake {
            Some(wake) => controls.with_wake(wake.clone()),
            None => controls,
        })
    }
}
