use super::super::{BridgeSubscriptionCounterValues, BridgeSubscriptionCounters};

impl BridgeSubscriptionCounters {
    pub fn from_subscription_preview_basis_admission() -> Self {
        Self::from_values(BridgeSubscriptionCounterValues {
            subscription_preview_basis_admission_count: 1,
            ..BridgeSubscriptionCounterValues::default()
        })
    }

    pub fn from_subscription_preview_activation() -> Self {
        Self::from_values(BridgeSubscriptionCounterValues {
            subscription_preview_activation_count: 1,
            ..BridgeSubscriptionCounterValues::default()
        })
    }
}
