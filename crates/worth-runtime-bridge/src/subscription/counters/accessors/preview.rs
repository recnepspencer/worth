use super::super::BridgeSubscriptionCounters;

impl BridgeSubscriptionCounters {
    pub fn subscription_preview_basis_admission_count(&self) -> usize {
        self.values.subscription_preview_basis_admission_count
    }

    pub fn subscription_preview_activation_count(&self) -> usize {
        self.values.subscription_preview_activation_count
    }
}
