use super::super::{BridgeSubscriptionCounterValues, BridgeSubscriptionCounters};

impl BridgeSubscriptionCounters {
    pub fn from_basis_binding() -> Self {
        Self::from_values(BridgeSubscriptionCounterValues {
            basis_request_count: 1,
            basis_binding_count: 1,
            ..Default::default()
        })
    }

    pub fn from_basis_kind_divergence_rejection() -> Self {
        Self::from_values(BridgeSubscriptionCounterValues {
            basis_request_count: 1,
            basis_rejection_count: 1,
            ..Default::default()
        })
    }

    pub fn from_basis_resolution_rejection() -> Self {
        Self::from_values(BridgeSubscriptionCounterValues {
            basis_request_count: 1,
            basis_rejection_count: 1,
            ..Default::default()
        })
    }

    pub fn from_signal_strategy_descriptor() -> Self {
        Self::from_values(BridgeSubscriptionCounterValues {
            signal_strategy_selection_count: 1,
            ..Default::default()
        })
    }

    pub fn from_admitted_subscription() -> Self {
        Self::from_values(BridgeSubscriptionCounterValues {
            basis_request_count: 1,
            basis_binding_count: 1,
            signal_strategy_selection_count: 1,
            admitted_subscription_count: 1,
            ..Default::default()
        })
    }

    pub fn from_lifecycle_record() -> Self {
        Self::from_values(BridgeSubscriptionCounterValues {
            lifecycle_record_count: 1,
            ..Default::default()
        })
    }
}
