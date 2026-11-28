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
}
