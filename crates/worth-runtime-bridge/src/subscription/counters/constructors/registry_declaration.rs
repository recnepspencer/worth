use super::super::{BridgeSubscriptionCounterValues, BridgeSubscriptionCounters};

impl BridgeSubscriptionCounters {
    pub fn from_frozen_registry(
        family_count: usize,
        family_supported_slice_kind_count: usize,
    ) -> Self {
        Self::from_values(BridgeSubscriptionCounterValues {
            family_registry_freeze_count: 1,
            family_count,
            family_supported_slice_kind_count,
            ..Default::default()
        })
    }

    pub fn from_declaration(
        declaration_input_slice_intent_count: usize,
        declaration_normalized_slice_intent_count: usize,
        declaration_deduplicated_slice_intent_count: usize,
    ) -> Self {
        Self::from_values(BridgeSubscriptionCounterValues {
            family_lookup_count: 1,
            declaration_count: 1,
            declaration_input_slice_intent_count,
            declaration_normalized_slice_intent_count,
            declaration_deduplicated_slice_intent_count,
            ..Default::default()
        })
    }

    pub fn from_rejection(
        declaration_input_slice_intent_count: usize,
        declaration_normalized_slice_intent_count: usize,
        declaration_deduplicated_slice_intent_count: usize,
    ) -> Self {
        Self::from_values(BridgeSubscriptionCounterValues {
            family_lookup_count: 1,
            declaration_input_slice_intent_count,
            declaration_normalized_slice_intent_count,
            declaration_deduplicated_slice_intent_count,
            declaration_rejection_count: 1,
            ..Default::default()
        })
    }
}
