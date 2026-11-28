use super::*;

mod lifecycle;

impl RuntimeBridge {
    /// Attaches one live Signal observation and optionally watches routed
    /// Relational publications. Consumers share the subscription's window.
    pub fn subscribe(
        &self,
        request: BridgeLiveSubscriptionRequest,
    ) -> Result<BridgeLiveSubscription, worth_signal::facade::SignalError> {
        self.live_subscriptions
            .subscribe(&self.signal_runtime_custody, request)
    }

    /// Opens a delivery window for a runtime that owns a typed publication.
    /// The published payload carries that runtime's evidence; this handle
    /// provides buffering and lifecycle without granting source mutation.
    pub fn subscribe_publications<Event: Send + Sync + 'static>(
        &self,
        options: BridgeLiveSubscriptionOptions,
    ) -> Option<BridgeLivePublicationWindow<Event>> {
        if options.coalescing == DeliveryCoalescing::BoundedBatch(0) {
            return None;
        }
        Some(
            self.live_subscriptions
                .subscribe_publications(self.signal_runtime_key, options),
        )
    }
}
